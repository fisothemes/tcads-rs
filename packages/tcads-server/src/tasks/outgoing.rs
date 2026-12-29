//! What waits to be sent: answers and other frames, and the samples of each subscription.

use super::notification_batch::{Sample, pack};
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

/// Turns what waits to be sent into as few frames as possible.
///
/// TwinCAT's router drops messages without an error when too many arrive together, so the samples
/// between two other frames are packed together. In tests against a local router, it held about 400
/// messages and delivered about 64 every millisecond, small or large. It also dropped some when they
/// were 100 MB in total.
///
/// Nothing follows a `PortClose`, because it ends the connection.
pub(crate) fn to_frames(outgoing: impl IntoIterator<Item = Outgoing>) -> Vec<AmsFrame> {
    let mut frames = Vec::new();
    let mut samples = Vec::new();
    for entry in outgoing {
        match entry {
            Outgoing::Samples(queue) => samples.extend(queue.take()),
            Outgoing::Frame(frame) => {
                frames.extend(pack(std::mem::take(&mut samples)));
                frames.push(frame);
                if ends_connection(&frames) {
                    break;
                }
            }
        }
    }
    frames.extend(pack(samples));
    frames
}

/// Whether the last frame is a `PortClose`.
pub(crate) fn ends_connection(frames: &[AmsFrame]) -> bool {
    let last = frames.last();
    last.is_some_and(|frame| frame.header().command() == AmsCommand::PortClose)
}
