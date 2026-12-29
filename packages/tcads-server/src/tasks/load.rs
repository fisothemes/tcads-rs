//! Limits how much the requests of one connection can take up.
//!
//! Every request takes a [`Slot`] when it arrives, and keeps it until its answer is written. So a
//! client that sends faster than it can be answered, or that never reads its answers, cannot fill
//! the server's memory.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tcads_core::protocol::{AdsReadRequest, AdsReadWriteRequest};
use tcads_core::{AMS_FRAME_MAX_LEN, AdsCommand, AmsFrame};

/// The most requests that can be waiting at once, for an answer or for that answer to be written.
const MAX_REQUESTS: usize = 10_000;

/// The most memory that waiting requests can take up (256 MiB): what they carry, and the answers
/// they ask for.
const MAX_BYTES: usize = 256 * 1024 * 1024;

/// What to do with a new request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Admission {
    /// Take it in.
    Accept,
    /// Refuse it with `AdsErrDeviceBusy`.
    Refuse,
    /// Drop it without an answer. Even the refusals are piling up.
    Ignore,
}

/// How much the waiting requests of one connection take up.
#[derive(Debug, Default)]
pub(crate) struct Load {
    requests: AtomicUsize,
    bytes: AtomicUsize,
}

impl Load {
    /// Decides what to do with a request that takes up `bytes`.
    pub fn admit(&self, bytes: usize) -> Admission {
        let requests = self.requests.load(Ordering::Relaxed);
        let total = self.bytes.load(Ordering::Relaxed) + bytes;

        if requests >= 2 * MAX_REQUESTS || total > 2 * MAX_BYTES {
            Admission::Ignore
        } else if requests >= MAX_REQUESTS || total > MAX_BYTES {
            Admission::Refuse
        } else {
            Admission::Accept
        }
    }
}

/// The share of one request, given back when this is dropped.
pub struct Slot {
    load: Arc<Load>,
    bytes: usize,
}

impl Slot {
    pub(crate) fn new(load: &Arc<Load>, bytes: usize) -> Self {
        load.requests.fetch_add(1, Ordering::Relaxed);
        load.bytes.fetch_add(bytes, Ordering::Relaxed);
        Self {
            load: Arc::clone(load),
            bytes,
        }
    }

    /// Changes how much the request takes up, once its answer is known.
    pub(crate) fn resize(&mut self, bytes: usize) {
        self.load.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.load.bytes.fetch_sub(self.bytes, Ordering::Relaxed);
        self.bytes = bytes;
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.load.requests.fetch_sub(1, Ordering::Relaxed);
        self.load.bytes.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

impl fmt::Debug for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Slot").finish_non_exhaustive()
    }
}

/// How much a request takes up: what it carries, and the longest answer it asks for.
pub(crate) fn request_bytes(command: AdsCommand, frame: &AmsFrame) -> usize {
    let asked = match command {
        AdsCommand::AdsRead => AdsReadRequest::try_from(frame).map_or(0, |r| r.length()),
        AdsCommand::AdsReadWrite => {
            AdsReadWriteRequest::try_from(frame).map_or(0, |r| r.read_length())
        }
        _ => 0,
    };
    // Some clients ask for far more than they expect. No answer is larger than a frame.
    frame.payload().len() + (asked as usize).min(AMS_FRAME_MAX_LEN)
}
