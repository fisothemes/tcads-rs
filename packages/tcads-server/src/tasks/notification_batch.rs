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
    devices: Vec<(Registry, Vec<BatchSample>)>,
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
        let sample = (notifier.handle(), timestamp, data.to_vec());
        match self.devices.iter_mut().find(|(r, _)| r.is_same(registry)) {
            Some((_, samples)) => samples.push(sample),
            None => self.devices.push((registry.clone(), vec![sample])),
        }
        Ok(())
    }

    /// Queues the samples for sending. An empty batch sends nothing.
    ///
    /// The limit of [`Notifier::set_limit`] also applies here. If a batch holds more samples than
    /// that for one subscription, the oldest ones are dropped.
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

/// A sample in a batch: its subscription, when it was taken, and its data.
pub(crate) type BatchSample = (AdsNotificationHandle, WindowsFileTime, Vec<u8>);

/// A frame does not grow past this size (1 MiB), unless the samples in it belong together.
const MAX_PACKED_LEN: usize = 1024 * 1024;

/// One sample and where it goes.
#[derive(Debug)]
pub(crate) struct Sample {
    pub handle: AdsNotificationHandle,
    pub client: AmsAddr,
    pub source: AmsAddr,
    pub timestamp: WindowsFileTime,
    /// Later samples have a higher number. Those of one batch have the same.
    pub order: u64,
    pub data: Vec<u8>,
}

/// Packs samples into as few frames as possible: one per client, unless they do not fit.
///
/// Samples are in the order they were sent, and those of one batch in the order of their
/// timestamps.
pub(crate) fn pack(mut samples: Vec<Sample>) -> Vec<AmsFrame> {
    // A stable sort, so samples with equal timestamps stay in the order they were added.
    samples.sort_by_key(|sample| (sample.client, sample.source, sample.order, sample.timestamp));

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

/// Panics if a sample with `data` does not fit in a frame. The writer must not find out, because
/// that would end the connection.
pub(crate) fn check_len(data: &[u8]) {
    const MAX: usize = AMS_FRAME_MAX_LEN
        - FrameBuilder::HEADER_SIZE
        - FrameBuilder::STAMP_SIZE
        - FrameBuilder::SAMPLE_SIZE;
    assert!(
        data.len() <= MAX,
        "Sample too large: {} bytes (max {MAX})",
        data.len()
    );
}

/// A notification frame for one client: stamps, each with its samples.
struct FrameBuilder {
    client: AmsAddr,
    source: AmsAddr,
    stamps: Vec<(WindowsFileTime, Vec<AdsNotificationSampleOwned>)>,
    size: usize,
    /// The order of the last sample.
    order: u64,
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
            order: 0,
        }
    }

    fn has_room_for(&self, sample: &Sample) -> bool {
        let limit = match self.order == sample.order {
            true => AMS_FRAME_MAX_LEN,
            false => MAX_PACKED_LEN,
        };
        (self.client, self.source) == (sample.client, sample.source)
            && self.size + self.cost(sample) <= limit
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
        self.order = sample.order;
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

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::*;
    use crate::tasks::test_util::{Connection, client, samples, server};
    use tcads_core::protocol::AdsDeviceNotification;

    fn sample(port: u16, handle: u32, order: u64, time: u64, data: Vec<u8>) -> Sample {
        Sample {
            handle: AdsNotificationHandle::new(handle),
            client: client(port),
            source: server(),
            timestamp: WindowsFileTime::from_raw(time),
            order,
            data,
        }
    }

    #[test]
    fn each_client_gets_one_frame() {
        let frames = pack(vec![
            sample(1, 1, 1, 10, vec![1]),
            sample(2, 2, 2, 20, vec![2]),
            sample(1, 3, 3, 30, vec![3]),
        ]);
        let sent: Vec<_> = frames.iter().map(samples).collect();
        assert_eq!(
            sent,
            [
                (client(1), vec![(1, vec![1]), (3, vec![3])]),
                (client(2), vec![(2, vec![2])])
            ]
        );
    }

    #[test]
    fn samples_with_the_same_time_share_a_stamp() {
        let frames = pack(vec![
            sample(1, 1, 1, 10, vec![1]),
            sample(1, 2, 1, 10, vec![2]),
            sample(1, 3, 2, 20, vec![3]),
        ]);
        let notification = AdsDeviceNotification::try_from(&frames[0]).unwrap();
        assert_eq!(notification.stamps().len(), 2);
        assert_eq!(notification.iter_samples().count(), 3);
    }

    #[test]
    fn only_samples_of_one_batch_make_a_large_frame() {
        let large = || vec![0; MAX_PACKED_LEN * 2 / 3];
        let separate = vec![sample(1, 1, 1, 10, large()), sample(1, 1, 2, 20, large())];
        assert_eq!(pack(separate).len(), 2);

        let batch = vec![sample(1, 1, 1, 10, large()), sample(1, 2, 1, 10, large())];
        assert_eq!(pack(batch).len(), 1);
    }

    #[test]
    #[should_panic(expected = "Sample too large")]
    fn a_sample_must_fit_in_a_frame() {
        check_len(&vec![0; AMS_FRAME_MAX_LEN]);
    }

    #[test]
    fn a_batch_sends_all_samples_with_one_time() {
        let connection = Connection::new();
        let (a, b) = (
            connection.subscribe(client(1)),
            connection.subscribe(client(1)),
        );

        let mut batch = NotificationBatch::new();
        batch.push(&a, [1]).unwrap();
        batch.push(&b, [2]).unwrap();
        assert!(connection.sent().is_empty());
        batch.send().unwrap();

        let frame = connection.answer();
        let notification = AdsDeviceNotification::try_from(&frame).unwrap();
        assert_eq!(notification.stamps().len(), 1);
        let expected = vec![
            (a.handle().as_u32(), vec![1]),
            (b.handle().as_u32(), vec![2]),
        ];
        assert_eq!(samples(&frame), (client(1), expected));
    }

    #[test]
    fn an_empty_batch_sends_nothing() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(1));
        let mut batch = NotificationBatch::default();
        assert!(matches!(
            batch.push(&notifier, []),
            Err(crate::Error::EmptyNotification)
        ));
        batch.send().unwrap();
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn a_batch_leaves_out_ended_subscriptions() {
        let connection = Connection::new();
        let (open, ended) = (
            connection.subscribe(client(1)),
            connection.subscribe(client(2)),
        );
        connection.registry.remove_client(client(2));

        let mut batch = NotificationBatch::new();
        batch.push(&ended, [1]).unwrap();
        batch.push(&open, [2]).unwrap();
        batch.send().unwrap();
        let expected = vec![(open.handle().as_u32(), vec![2])];
        assert_eq!(samples(&connection.answer()), (client(1), expected));
    }

    #[test]
    fn a_lost_connection_does_not_stop_the_others() {
        let (lost, working) = (Connection::new(), Connection::new());
        let mut batch = NotificationBatch::new();
        let (a, b) = (lost.subscribe(client(1)), working.subscribe(client(1)));
        batch.push(&a, [1]).unwrap();
        batch.push(&b, [2]).unwrap();
        lost.registry.close();

        assert!(matches!(batch.send(), Err(crate::Error::Disconnected)));
        assert_eq!(working.sent().len(), 1);
    }
}
