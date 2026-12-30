//! What waits to be sent: answers and other frames, and the samples of each subscription.

use super::load::Slot;
use super::notification_batch::{Sample, pack};
use std::borrow::Borrow;
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tcads_core::{AmsCommand, AmsFrame};

/// How many unsent samples a subscription holds, unless you change it with
/// [`Notifier::set_limit`](super::Notifier::set_limit).
pub const DEFAULT_LIMIT: usize = 10_000;

/// The most entries the writer takes from its queue at once.
pub(crate) const MAX_WAITING: usize = 10_000;

/// An entry in the queue to the writer.
#[derive(Debug)]
pub enum Outgoing {
    /// A frame to send as it is.
    Frame(AmsFrame),
    /// The answer to a request, with the slot to give back once it is written.
    Answer(AmsFrame, Slot),
    /// A subscription has samples to send.
    Samples(Arc<SampleQueue>),
}

impl From<AmsFrame> for Outgoing {
    fn from(frame: AmsFrame) -> Self {
        Self::Frame(frame)
    }
}

/// The samples of one subscription that are not sent yet.
///
/// Holds a limited number of them. When it is full, the oldest sample makes room for the new one,
/// so the client always ends up with the latest value.
pub struct SampleQueue(Mutex<Inner>);

struct Inner {
    samples: VecDeque<Sample>,
    limit: usize,
    missed: u64,
}

impl SampleQueue {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(Inner {
            samples: VecDeque::new(),
            limit: DEFAULT_LIMIT,
            missed: 0,
        }))
    }

    /// Adds a sample. Returns whether the queue was empty, so that the writer has to be told.
    pub(crate) fn push(&self, sample: Sample) -> bool {
        let mut inner = self.lock();
        let was_empty = inner.samples.is_empty();
        inner.samples.push_back(sample);
        while inner.samples.len() > inner.limit {
            inner.samples.pop_front();
            inner.missed += 1;
        }
        was_empty
    }

    /// Takes every sample, and leaves the queue empty.
    fn take(&self) -> VecDeque<Sample> {
        std::mem::take(&mut self.lock().samples)
    }

    pub(crate) fn set_limit(&self, limit: usize) {
        self.lock().limit = limit.max(1);
    }

    pub(crate) fn missed(&self) -> u64 {
        self.lock().missed
    }

    /// Ignores poisoning. No code that can panic runs under the lock.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for SampleQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SampleQueue").finish_non_exhaustive()
    }
}

/// A frame that is ready to be written. Dropping it gives back the slot of its request.
pub(crate) struct Ready {
    frame: AmsFrame,
    _slot: Option<Slot>,
}

impl Borrow<AmsFrame> for Ready {
    fn borrow(&self) -> &AmsFrame {
        &self.frame
    }
}

/// Turns what waits to be sent into as few frames as possible.
///
/// TwinCAT's router drops messages without an error when too many arrive together, so the samples
/// between two other frames are packed together. In tests against a local router, it held about 400
/// messages and delivered about 64 every millisecond, small or large. It also dropped some when they
/// were 10 MB or more in total.
///
/// Nothing follows a `PortClose`, because it ends the connection.
pub(crate) fn to_frames(outgoing: impl IntoIterator<Item = Outgoing>) -> Vec<Ready> {
    let mut frames = Vec::new();
    let mut samples = Vec::new();
    for entry in outgoing {
        let (frame, slot) = match entry {
            Outgoing::Samples(queue) => {
                samples.extend(queue.take());
                continue;
            }
            Outgoing::Frame(frame) => (frame, None),
            Outgoing::Answer(frame, slot) => (frame, Some(slot)),
        };
        pack_into(&mut frames, &mut samples);
        frames.push(Ready { frame, _slot: slot });
        if ends_connection(&frames) {
            break;
        }
    }
    pack_into(&mut frames, &mut samples);
    frames
}

fn pack_into(frames: &mut Vec<Ready>, samples: &mut Vec<Sample>) {
    let packed = pack(std::mem::take(samples)).into_iter();
    frames.extend(packed.map(|frame| Ready { frame, _slot: None }));
}

/// Whether the last frame is a `PortClose`.
pub(crate) fn ends_connection(frames: &[Ready]) -> bool {
    let last = frames.last();
    last.is_some_and(|ready| ready.frame.header().command() == AmsCommand::PortClose)
}

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::*;
    use crate::tasks::test_util::{client, frames, samples, server};
    use tcads_core::{AdsNotificationHandle, WindowsFileTime};

    fn sample(handle: u32, order: u64) -> Sample {
        Sample {
            handle: AdsNotificationHandle::new(handle),
            client: client(1),
            source: server(),
            timestamp: WindowsFileTime::from_raw(order),
            order,
            data: vec![order as u8],
        }
    }

    fn queue(samples: impl IntoIterator<Item = Sample>) -> Outgoing {
        let queue = SampleQueue::new();
        samples.into_iter().for_each(|sample| {
            queue.push(sample);
        });
        Outgoing::Samples(Arc::new(queue))
    }

    #[test]
    fn only_the_first_sample_wakes_the_writer() {
        let queue = SampleQueue::new();
        assert!(queue.push(sample(1, 1)));
        assert!(!queue.push(sample(1, 2)));
        assert_eq!(queue.take().len(), 2);
        assert!(queue.push(sample(1, 3)));
    }

    #[test]
    fn a_full_queue_drops_the_oldest_samples_and_counts_them() {
        let queue = SampleQueue::new();
        queue.set_limit(2);
        (1..=5).for_each(|order| {
            queue.push(sample(1, order));
        });
        assert_eq!(queue.missed(), 3);
        let orders: Vec<_> = queue.take().iter().map(|sample| sample.order).collect();
        assert_eq!(orders, [4, 5]);
    }

    #[test]
    fn the_limit_is_at_least_one() {
        let queue = SampleQueue::new();
        queue.set_limit(0);
        queue.push(sample(1, 1));
        assert_eq!((queue.take().len(), queue.missed()), (1, 0));
    }

    #[test]
    fn samples_between_two_frames_are_packed_together() {
        let frame = || Outgoing::Frame(AmsFrame::empty(AmsCommand::GetLocalNetId));
        let sent = frames(&to_frames([
            queue([sample(1, 1), sample(1, 3)]),
            queue([sample(2, 2)]),
            frame(),
            queue([sample(1, 4)]),
        ]));

        assert_eq!(sent.len(), 3);
        // In the order they were sent, although they come from two subscriptions.
        let expected = vec![(1, vec![1]), (2, vec![2]), (1, vec![3])];
        assert_eq!(samples(&sent[0]), (client(1), expected));
        assert_eq!(sent[1].header().command(), AmsCommand::GetLocalNetId);
        assert_eq!(samples(&sent[2]), (client(1), vec![(1, vec![4])]));
    }

    #[test]
    fn nothing_follows_a_port_close() {
        let ready = to_frames([
            queue([sample(1, 1)]),
            Outgoing::Frame(AmsFrame::empty(AmsCommand::PortClose)),
            queue([sample(1, 2)]),
        ]);
        assert_eq!(ready.len(), 2);
        assert!(ends_connection(&ready));
        assert!(!ends_connection(&ready[..1]));
        assert!(!ends_connection(&[]));
    }
}
