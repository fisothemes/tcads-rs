//! The state every part of a connection shares: the outgoing queue, and the requests that
//! still need an answer.

use super::responder::error_resp_frame;
use std::collections::HashMap;
use std::fmt;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tcads_core::protocol::PortCloseRequest;
use tcads_core::{AdsCommand, AdsReturnCode, AmsAddr, AmsFrame, AmsPort, InvokeId};

/// Tracks the requests of one connection that are not answered yet, and queues every frame the
/// server sends.
///
/// Cheap to clone: every clone refers to the same connection. The reader, each
/// [`Responder`](super::responder::Responder) and each
/// [`ShutdownToken`](crate::devices::blocking::ShutdownToken) hold one.
///
/// # Closing
///
/// The registry owns the only [`Sender`] to the writer thread, and drops it when it closes. The
/// writer then finishes its queue and exits, however many clones of the registry still exist.
/// Requests without an answer get `AdsErrDeviceAborted` first.
///
/// # Locking
///
/// Checking that a request is still open and queueing its answer happen under one lock, so a
/// request gets exactly one answer, and nothing is queued after the connection closes. The lock
/// is never held during I/O.
#[derive(Clone)]
pub struct Registry(Arc<Mutex<Inner>>);

struct Inner {
    /// `None` once the registry is closed.
    write_tx: Option<Sender<AmsFrame>>,
    /// Plain data only. Storing a `Responder` here would create a reference cycle, and dropping
    /// one under the lock would deadlock.
    pending: HashMap<RequestId, PendingRequest>,
    next_id: u64,
}

/// Identifies a pending request. Invoke IDs cannot do this, because clients choose them and may
/// reuse one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RequestId(u64);

/// What it takes to answer a request with an error. The addresses are those of the answer:
/// `target` is the client, `source` is this server.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingRequest {
    pub target: AmsAddr,
    pub source: AmsAddr,
    pub command: AdsCommand,
    pub invoke_id: InvokeId,
}

impl PendingRequest {
    fn aborted(&self) -> AmsFrame {
        error_resp_frame(
            self.target,
            self.source,
            self.command,
            self.invoke_id,
            AdsReturnCode::AdsErrDeviceAborted,
        )
    }
}

impl Registry {
    /// Creates a registry that queues its frames on `write_tx`.
    pub fn new(write_tx: Sender<AmsFrame>) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            write_tx: Some(write_tx),
            pending: HashMap::new(),
            next_id: 0,
        })))
    }

    /// Registers a request that needs an answer. Once the registry is closed the request is not
    /// stored, and answering it returns [`Error::Disconnected`](crate::Error::Disconnected).
    pub(crate) fn register(&self, request: PendingRequest) -> RequestId {
        let mut inner = self.lock();
        let id = RequestId(inner.next_id);
        inner.next_id += 1;
        if inner.write_tx.is_some() {
            inner.pending.insert(id, request);
        }
        id
    }

    /// Whether a request still needs an answer.
    pub(crate) fn is_pending(&self, id: RequestId) -> bool {
        self.lock().pending.contains_key(&id)
    }

    /// Queues the answer to a request, unless it was already answered.
    pub(crate) fn answer(&self, id: RequestId, frame: AmsFrame) -> crate::Result<()> {
        let mut inner = self.lock();
        if inner.pending.remove(&id).is_none() {
            return Err(crate::Error::Disconnected);
        }
        inner.send(frame)
    }

    /// Answers a request with `AdsErrDeviceAborted`, unless it was already answered.
    pub(crate) fn abort(&self, id: RequestId) {
        let mut inner = self.lock();
        if let Some(request) = inner.pending.remove(&id) {
            let _ = inner.send(request.aborted());
        }
    }

    /// Queues a frame that belongs to no registered request.
    pub(crate) fn send(&self, frame: AmsFrame) -> crate::Result<()> {
        self.lock().send(frame)
    }

    /// Aborts every pending request, queues a `PortClose` for `port` and closes the registry.
    /// Does nothing if it is already closed.
    pub(crate) fn shutdown(&self, port: AmsPort) {
        self.lock()
            .close(Some(PortCloseRequest::new(port).into_frame()));
    }

    /// Aborts every pending request and closes the registry. Does nothing if it is already
    /// closed.
    pub(crate) fn close(&self) {
        self.lock().close(None);
    }

    /// Ignores poisoning, because `Drop` impls come through here and must not panic.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    fn send(&mut self, frame: AmsFrame) -> crate::Result<()> {
        let write_tx = self.write_tx.as_ref().ok_or(crate::Error::Disconnected)?;
        if write_tx.send(frame).is_err() {
            // The writer is gone, so nothing can be sent any more.
            self.write_tx = None;
            self.pending.clear();
            return Err(crate::Error::Disconnected);
        }
        Ok(())
    }

    fn close(&mut self, last: Option<AmsFrame>) {
        let Some(write_tx) = self.write_tx.take() else {
            return;
        };
        for (_, request) in self.pending.drain() {
            let _ = write_tx.send(request.aborted());
        }
        if let Some(frame) = last {
            let _ = write_tx.send(frame);
        }
    }
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry").finish_non_exhaustive()
    }
}
