use super::{Notifier, Registry};
use tcads_core::protocol::{
    AdsDeviceNotificationOwned, AdsNotificationSampleOwned, AdsStampHeaderOwned,
};
use tcads_core::{AMS_FRAME_MAX_LEN, AdsNotificationHandle, AmsAddr, AmsFrame, WindowsFileTime};

/// Collects samples of many subscriptions and sends them together.
///
/// Each client gets one frame with all of its samples, instead of one frame per sample. Samples
/// with the same timestamp are marked as taken at the same moment.
///
/// The subscriptions can belong to any mix of clients, and can have been made one by one or by a
/// sum command. A single subscription can also have several samples, for a client that asked for
/// them to be buffered with
/// [`AdsNotificationAttrib::max_delay`](tcads_core::AdsNotificationAttrib::max_delay).
///
/// Within a frame, samples are in the order of their timestamps. If a client's samples do not
/// fit in one frame, they are split over several.
///
/// # Example
///
/// Sends every subscriber its value, all with one timestamp.
///
/// ```no_run
/// use tcads_core::IndexOffset;
/// use tcads_server::devices::blocking::{NotificationBatch, Notifier};
///
/// # fn read_value(_: IndexOffset) -> [u8; 4] { [0; 4] }
/// fn send_all(subscribers: &[(IndexOffset, Notifier)]) -> tcads_server::Result<()> {
///     let mut batch = NotificationBatch::new();
///     for (offset, notifier) in subscribers {
///         batch.push(notifier, read_value(*offset))?;
///     }
///     batch.send()
/// }
/// ```
#[derive(Debug)]
#[must_use = "nothing is sent until you call `send`"]
pub struct NotificationBatch {
    timestamp: WindowsFileTime,
    /// The samples for each server device the notifiers belong to. Nearly always just one.
    devices: Vec<(Registry, Vec<Sample>)>,
}

impl NotificationBatch {
    /// Creates an empty batch. Samples added with [`push`](Self::push) get the current time, the
    /// same for all of them.
    pub fn new() -> Self {
        Self {
            timestamp: WindowsFileTime::now(),
            devices: Vec::new(),
        }
    }

    /// Adds a sample, stamped with the time the batch was created.
    ///
    /// # Errors
    ///
    /// [`Error::EmptyNotification`](crate::Error::EmptyNotification) if `data` is empty, because
    /// the client would read that as the end of the subscription. The rest of the batch is
    /// unaffected.
    pub fn push(&mut self, notifier: &Notifier, data: impl AsRef<[u8]>) -> crate::Result<()> {
        self.push_at(notifier, self.timestamp, data)
    }

    /// Adds a sample, stamped with `timestamp`. See [`push`](Self::push) for the errors.
    pub fn push_at(
        &mut self,
        notifier: &Notifier,
        timestamp: WindowsFileTime,
        data: impl AsRef<[u8]>,
    ) -> crate::Result<()> {
        let data = data.as_ref();
        if data.is_empty() {
            return Err(crate::Error::EmptyNotification);
        }

        let registry = notifier.registry();
        let sample = Sample::new(
            notifier.handle(),
            notifier.client(),
            notifier.source(),
            timestamp,
            data,
        );
        match self.devices.iter_mut().find(|(r, _)| r.is_same(registry)) {
            Some((_, samples)) => samples.push(sample),
            None => self.devices.push((registry.clone(), vec![sample])),
        }
        Ok(())
    }

    /// Queues the samples for sending. An empty batch sends nothing.
    ///
    /// Samples of subscriptions that have ended are left out, and the others are still sent. You
    /// learn about ended subscriptions through
    /// [`AdsRequest::NotificationClosed`](super::AdsRequest::NotificationClosed), or with
    /// [`Notifier::is_open`].
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    ///
    /// # Panics
    ///
    /// If a single sample does not fit in a frame of
    /// [`AMS_FRAME_MAX_LEN`].
    pub fn send(self) -> crate::Result<()> {
        let mut result = Ok(());
        for (registry, samples) in self.devices {
            // One lost connection must not keep the samples from the other devices' clients.
            result = result.and(registry.publish_batch(samples));
        }
        result
    }
}

impl Default for NotificationBatch {
    fn default() -> Self {
        Self::new()
    }
}

/// One sample and where it goes.
#[derive(Debug)]
pub(crate) struct Sample {
    handle: AdsNotificationHandle,
    client: AmsAddr,
    source: AmsAddr,
    timestamp: WindowsFileTime,
    data: Vec<u8>,
}

impl Sample {
    pub(crate) fn new(
        handle: AdsNotificationHandle,
        client: AmsAddr,
        source: AmsAddr,
        timestamp: WindowsFileTime,
        data: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            handle,
            client,
            source,
            timestamp,
            data: data.into(),
        }
    }

    pub(crate) fn handle(&self) -> AdsNotificationHandle {
        self.handle
    }
}

/// Packs samples into as few frames as possible: one per client, unless they do not fit.
pub(crate) fn pack(mut samples: Vec<Sample>) -> Vec<AmsFrame> {
    // A stable sort, so samples with equal timestamps stay in the order they were added.
    samples.sort_by_key(|sample| (sample.client, sample.source, sample.timestamp));

    let mut frames: Vec<FrameBuilder> = Vec::new();
    for sample in samples {
        match frames.last_mut() {
            Some(frame) if frame.has_room_for(&sample) => frame.push(sample),
            _ => {
                let mut frame = FrameBuilder::new(sample.client, sample.source);
                frame.push(sample);
                frames.push(frame);
            }
        }
    }
    frames.into_iter().map(FrameBuilder::build).collect()
}

/// A notification frame for one client: stamps, each with its samples.
struct FrameBuilder {
    client: AmsAddr,
    source: AmsAddr,
    stamps: Vec<(WindowsFileTime, Vec<AdsNotificationSampleOwned>)>,
    size: usize,
}

impl FrameBuilder {
    /// ADS header, length and number of stamps.
    const HEADER_SIZE: usize = 32 + 4 + 4;
    /// Timestamp and number of samples.
    const STAMP_SIZE: usize = 8 + 4;
    /// Handle and length, in front of the data.
    const SAMPLE_SIZE: usize = 4 + 4;

    fn new(client: AmsAddr, source: AmsAddr) -> Self {
        Self {
            client,
            source,
            stamps: Vec::new(),
            size: Self::HEADER_SIZE,
        }
    }

    fn has_room_for(&self, sample: &Sample) -> bool {
        (self.client, self.source) == (sample.client, sample.source)
            && self.size + self.cost(sample) <= AMS_FRAME_MAX_LEN
    }

    /// The bytes `sample` would add.
    fn cost(&self, sample: &Sample) -> usize {
        let stamp = match self.stamps.last() {
            Some((timestamp, _)) if *timestamp == sample.timestamp => 0,
            _ => Self::STAMP_SIZE,
        };
        stamp + Self::SAMPLE_SIZE + sample.data.len()
    }

    fn push(&mut self, sample: Sample) {
        self.size += self.cost(&sample);
        let owned = AdsNotificationSampleOwned::new(sample.handle, sample.data);
        match self.stamps.last_mut() {
            Some((timestamp, samples)) if *timestamp == sample.timestamp => samples.push(owned),
            _ => self.stamps.push((sample.timestamp, vec![owned])),
        }
    }

    fn build(self) -> AmsFrame {
        let stamps = self
            .stamps
            .into_iter()
            .map(|(timestamp, samples)| AdsStampHeaderOwned::new(timestamp, samples))
            .collect::<Vec<_>>();
        AdsDeviceNotificationOwned::new(self.client, self.source, stamps).into_frame()
    }
}
