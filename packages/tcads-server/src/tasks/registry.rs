//! The state every part of a connection shares: the outgoing queue, the requests that still need
//! an answer, and the open subscriptions.

use super::FrameSender;
use super::load::{Admission, Load, Slot};
use super::notification_batch::{BatchSample, Sample, check_len};
use super::outgoing::{Outgoing, SampleQueue};
use super::responder::error_resp_frame;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tcads_core::protocol::{AdsDeleteDeviceNotificationResponse, PortCloseRequest};
use tcads_core::{
    AdsCommand, AdsNotificationHandle, AdsReturnCode, AmsAddr, AmsFrame, AmsPort, InvokeId,
    WindowsFileTime,
};

/// Tracks the unanswered requests and open subscriptions of one connection, and queues every
/// frame the server sends.
///
/// Cheap to clone: every clone refers to the same connection. The reader, each
/// [`Responder`](super::responder::Responder), each [`Notifier`](super::Notifier) and each
/// [`ShutdownToken`](crate::devices::ads_device::ShutdownToken) hold one.
///
/// # Closing
///
/// The registry owns the only [`FrameSender`] to the writer, and drops it when it closes. The
/// writer then finishes its queue and exits, however many clones of the registry still exist.
/// Before that, requests without an answer get `AdsErrDeviceAborted`, and every subscriber gets a
/// sample without data after its other samples.
///
/// # Locking
///
/// Checking that a request or subscription is still open and queueing its frame happen under one
/// lock. So a request gets exactly one answer, no sample follows the end of its subscription, and
/// nothing is queued after the connection closes. The lock is never held during I/O.
#[derive(Clone)]
pub struct Registry(Arc<Mutex<Inner>>);

struct Inner {
    /// `None` once the registry is closed.
    write_tx: Option<FrameSender>,
    /// Plain data only, here and in `subscriptions`. Storing a `Responder` or a `Notifier` would
    /// create a reference cycle, and dropping one under the lock would deadlock.
    pending: HashMap<RequestId, (PendingRequest, Option<Slot>)>,
    /// What the waiting requests take up, and the slot of the request the reader is handling now.
    load: Arc<Load>,
    arriving: Option<Slot>,
    next_id: u64,
    subscriptions: HashMap<AdsNotificationHandle, Subscription>,
    last_handle: u32,
    /// Counts what was sent, so samples of different subscriptions stay in order.
    order: u64,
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
    fn refused(&self, code: AdsReturnCode) -> AmsFrame {
        error_resp_frame(self.target, self.source, self.command, self.invoke_id, code)
    }

    fn aborted(&self) -> AmsFrame {
        self.refused(AdsReturnCode::AdsErrDeviceAborted)
    }
}

/// The data of the sample that tells a client its handle is no longer valid.
const ENDED: Vec<u8> = Vec::new();

/// An open subscription, and its samples that are not sent yet.
#[derive(Debug, Clone)]
struct Subscription {
    client: AmsAddr,
    source: AmsAddr,
    samples: Arc<SampleQueue>,
}

impl Subscription {
    /// Queues a sample. Returns what to send to the writer, if it does not know yet that this
    /// subscription has samples.
    fn queue(
        &self,
        handle: AdsNotificationHandle,
        timestamp: WindowsFileTime,
        order: u64,
        data: Vec<u8>,
    ) -> Option<Outgoing> {
        let was_empty = self.samples.push(Sample {
            handle,
            client: self.client,
            source: self.source,
            timestamp,
            order,
            data,
        });
        was_empty.then(|| Outgoing::Samples(Arc::clone(&self.samples)))
    }
}

impl Registry {
    /// Creates a registry that queues its frames on `write_tx`.
    pub fn new(write_tx: impl Into<FrameSender>) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            write_tx: Some(write_tx.into()),
            pending: HashMap::new(),
            load: Arc::default(),
            arriving: None,
            next_id: 0,
            subscriptions: HashMap::new(),
            last_handle: 0,
            order: 0,
        })))
    }

    /// Registers a request that needs an answer. Once the registry is closed the request is not
    /// stored, and answering it returns [`Error::Disconnected`](crate::Error::Disconnected).
    pub(crate) fn register(&self, request: PendingRequest) -> RequestId {
        let mut inner = self.lock();
        let id = RequestId(inner.next_id);
        inner.next_id += 1;
        let slot = inner.arriving.take();
        if inner.write_tx.is_some() {
            inner.pending.insert(id, (request, slot));
        }
        id
    }

    /// Decides what to do with a new request that takes up `bytes`, and gives it a slot unless it
    /// is ignored. The slot goes to whatever answers the request next.
    pub(crate) fn admit(&self, bytes: usize) -> Admission {
        let mut inner = self.lock();
        let admission = inner.load.admit(bytes);
        inner.arriving = match admission {
            Admission::Accept | Admission::Refuse => Some(Slot::new(&inner.load, bytes)),
            Admission::Ignore => None,
        };
        admission
    }

    /// Whether a request still needs an answer.
    pub(crate) fn is_pending(&self, id: RequestId) -> bool {
        self.lock().pending.contains_key(&id)
    }

    /// Queues the answer to a request, unless it was already answered.
    pub(crate) fn answer(&self, id: RequestId, frame: AmsFrame) -> crate::Result<()> {
        let mut inner = self.lock();
        let Some((_, slot)) = inner.pending.remove(&id) else {
            return Err(crate::Error::Disconnected);
        };
        inner.send_answer(frame, slot)
    }

    /// Answers a request with an error code, unless it was already answered.
    pub(crate) fn refuse(&self, id: RequestId, code: AdsReturnCode) {
        let mut inner = self.lock();
        if let Some((request, slot)) = inner.pending.remove(&id) {
            let _ = inner.send_answer(request.refused(code), slot);
        }
    }

    /// Opens `count` subscriptions for the client of a pending request, and answers the request
    /// with the frame `answer` builds from their handles. The answer is queued before any sample
    /// can be.
    ///
    /// `answer` runs under the lock, so it must not use the registry.
    pub(crate) fn subscribe(
        &self,
        id: RequestId,
        count: usize,
        answer: impl FnOnce(&[AdsNotificationHandle]) -> AmsFrame,
    ) -> crate::Result<Vec<(AdsNotificationHandle, Arc<SampleQueue>)>> {
        let mut inner = self.lock();
        let Some((request, slot)) = inner.pending.remove(&id) else {
            return Err(crate::Error::Disconnected);
        };

        let handles: Vec<_> = (0..count).map(|_| inner.next_handle()).collect();
        inner.send_answer(answer(&handles), slot)?;

        let mut opened = Vec::with_capacity(count);
        for handle in handles {
            let samples = Arc::new(SampleQueue::new());
            let subscription = Subscription {
                client: request.target,
                source: request.source,
                samples: Arc::clone(&samples),
            };
            inner.subscriptions.insert(handle, subscription);
            opened.push((handle, samples));
        }
        Ok(opened)
    }

    /// Whether a subscription is open.
    pub(crate) fn is_subscribed(&self, handle: AdsNotificationHandle) -> bool {
        self.lock().subscriptions.contains_key(&handle)
    }

    /// Queues a sample for a subscription, if it is still open.
    pub(crate) fn publish(
        &self,
        handle: AdsNotificationHandle,
        timestamp: WindowsFileTime,
        data: Vec<u8>,
    ) -> crate::Result<()> {
        check_len(&data);
        let mut inner = self.lock();
        if inner.write_tx.is_none() {
            return Err(crate::Error::Disconnected);
        }
        inner.order += 1;
        let order = inner.order;
        let Some(subscription) = inner.subscriptions.get(&handle) else {
            return Err(crate::Error::NotificationClosed);
        };
        match subscription.queue(handle, timestamp, order, data) {
            Some(samples) => inner.send(samples),
            None => Ok(()),
        }
    }

    /// Queues samples for many subscriptions, leaving out those that have ended.
    pub(crate) fn publish_batch(&self, mut samples: Vec<BatchSample>) -> crate::Result<()> {
        samples.iter().for_each(|(_, _, data)| check_len(data));
        samples.sort_by_key(|(_, timestamp, _)| *timestamp);

        let mut inner = self.lock();
        if inner.write_tx.is_none() {
            return Err(crate::Error::Disconnected);
        }
        inner.order += 1;
        let order = inner.order;
        for (handle, timestamp, data) in samples {
            let subscription = inner.subscriptions.get(&handle);
            if let Some(samples) =
                subscription.and_then(|s| s.queue(handle, timestamp, order, data))
            {
                inner.send(samples)?;
            }
        }
        Ok(())
    }

    /// Whether `other` refers to the same connection.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Ends a subscription from the server's side and tells the client. Does nothing if it has
    /// already ended.
    pub(crate) fn unsubscribe(&self, handle: AdsNotificationHandle) {
        let mut inner = self.lock();
        if let Some(subscription) = inner.subscriptions.remove(&handle) {
            inner.order += 1;
            let order = inner.order;
            if let Some(samples) = subscription.queue(handle, WindowsFileTime::now(), order, ENDED)
            {
                let _ = inner.send(samples);
            }
        }
    }

    /// Ends a subscription because its client asked for it, and answers the client. Returns
    /// `false`, without an answer, if `client` has no such subscription.
    pub(crate) fn unsubscribe_client(
        &self,
        handle: AdsNotificationHandle,
        client: AmsAddr,
        invoke_id: InvokeId,
    ) -> bool {
        let mut inner = self.lock();
        let Some(subscription) = inner
            .subscriptions
            .get(&handle)
            .cloned()
            .filter(|subscription| subscription.client == client)
        else {
            return false;
        };

        inner.subscriptions.remove(&handle);
        let slot = inner.arriving.take();
        let _ = inner.send_answer(
            AdsDeleteDeviceNotificationResponse::new(
                subscription.client,
                subscription.source,
                invoke_id,
                AdsReturnCode::Ok,
            )
            .into_frame(),
            slot,
        );
        true
    }

    /// Ends the given subscriptions of `client`, and answers it with the frame `answer` builds.
    /// Returns, for each handle, whether `client` had that subscription.
    ///
    /// `answer` runs under the lock, so it must not use the registry.
    pub(crate) fn unsubscribe_client_batch(
        &self,
        handles: &[AdsNotificationHandle],
        client: AmsAddr,
        answer: impl FnOnce(&[bool]) -> AmsFrame,
    ) -> Vec<bool> {
        let mut inner = self.lock();
        let ended: Vec<bool> = handles
            .iter()
            .map(|handle| {
                let owned = inner
                    .subscriptions
                    .get(handle)
                    .is_some_and(|subscription| subscription.client == client);
                if owned {
                    inner.subscriptions.remove(handle);
                }
                owned
            })
            .collect();
        let slot = inner.arriving.take();
        let _ = inner.send_answer(answer(&ended), slot);
        ended
    }

    /// Ends every subscription of a client that is gone, without sending it anything. Returns
    /// the handles that were open.
    pub(crate) fn remove_client(&self, client: AmsAddr) -> Vec<AdsNotificationHandle> {
        let mut inner = self.lock();
        let handles: Vec<_> = inner
            .subscriptions
            .iter()
            .filter(|(_, subscription)| subscription.client == client)
            .map(|(handle, _)| *handle)
            .collect();
        for handle in &handles {
            inner.subscriptions.remove(handle);
        }
        handles
    }

    /// Queues the answer to the request the reader is handling now, when it is not registered.
    pub(crate) fn reject(&self, frame: AmsFrame) -> crate::Result<()> {
        let mut inner = self.lock();
        let slot = inner.arriving.take();
        inner.send_answer(frame, slot)
    }

    /// Aborts every pending request, ends every subscription, queues a `PortClose` for `port` and
    /// closes the registry.
    /// Does nothing if it is already closed.
    pub(crate) fn shutdown(&self, port: AmsPort) {
        self.lock()
            .close(Some(PortCloseRequest::new(port).into_frame()));
    }

    /// Aborts every pending request, ends every subscription and closes the registry. Does
    /// nothing if it is already closed.
    pub(crate) fn close(&self) {
        self.lock().close(None);
    }

    /// Ignores poisoning, because `Drop` impls come through here and must not panic.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    /// Returns a handle no open subscription uses. Counts up from 1, so a handle only comes back
    /// after all others were used.
    fn next_handle(&mut self) -> AdsNotificationHandle {
        loop {
            self.last_handle = self.last_handle.wrapping_add(1).max(1);
            let handle = AdsNotificationHandle::new(self.last_handle);
            if !self.subscriptions.contains_key(&handle) {
                return handle;
            }
        }
    }

    /// Queues an answer. Its slot is given back once it is written.
    fn send_answer(&mut self, frame: AmsFrame, slot: Option<Slot>) -> crate::Result<()> {
        match slot {
            Some(mut slot) => {
                slot.resize(frame.payload().len());
                self.send(Outgoing::Answer(frame, slot))
            }
            None => self.send(frame),
        }
    }

    fn send(&mut self, outgoing: impl Into<Outgoing>) -> crate::Result<()> {
        let write_tx = self.write_tx.as_ref().ok_or(crate::Error::Disconnected)?;
        if write_tx.send(outgoing).is_err() {
            // The writer is gone, so nothing can be sent any more.
            self.write_tx = None;
            self.pending.clear();
            self.subscriptions.clear();
            return Err(crate::Error::Disconnected);
        }
        Ok(())
    }

    fn close(&mut self, last: Option<AmsFrame>) {
        for (_, (request, slot)) in std::mem::take(&mut self.pending) {
            let _ = self.send_answer(request.aborted(), slot);
        }
        let now = WindowsFileTime::now();
        self.order += 1;
        for (handle, subscription) in std::mem::take(&mut self.subscriptions) {
            if let Some(samples) = subscription.queue(handle, now, self.order, ENDED) {
                let _ = self.send(samples);
            }
        }
        if let Some(frame) = last {
            let _ = self.send(frame);
        }
        self.write_tx = None;
    }
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry").finish_non_exhaustive()
    }
}

/// Closes the registry when the reader ends, even if it panics.
pub(super) struct CloseOnDrop(pub Registry);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::*;
    use crate::tasks::test_util::{Connection, client, header, samples, server};
    use std::sync::mpsc::channel;
    use tcads_core::AmsCommand;

    fn pending(port: u16, invoke_id: InvokeId) -> PendingRequest {
        PendingRequest {
            target: client(port),
            source: server(),
            command: AdsCommand::AdsRead,
            invoke_id,
        }
    }

    fn frame() -> AmsFrame {
        AmsFrame::empty(AmsCommand::AdsCommand)
    }

    #[test]
    fn a_request_gets_exactly_one_answer() {
        let connection = Connection::new();
        let registry = &connection.registry;
        let id = registry.register(pending(1, 1));
        assert!(registry.is_pending(id));

        registry.answer(id, frame()).unwrap();
        assert!(!registry.is_pending(id));
        assert_eq!(connection.sent(), [frame()]);

        assert!(registry.answer(id, frame()).is_err());
        registry.refuse(id, AdsReturnCode::AdsErrDeviceBusy);
        assert!(connection.sent().is_empty());
    }

    /// Clients choose the invoke IDs, so two requests can have the same one.
    #[test]
    fn requests_with_the_same_invoke_id_are_separate() {
        let connection = Connection::new();
        let registry = &connection.registry;
        let (a, b) = (
            registry.register(pending(1, 9)),
            registry.register(pending(1, 9)),
        );
        registry.answer(a, frame()).unwrap();
        assert!(registry.is_pending(b));
    }

    #[test]
    fn a_request_can_be_refused_without_its_responder() {
        let connection = Connection::new();
        let id = connection.registry.register(pending(3, 9));
        let busy = AdsReturnCode::AdsErrDeviceBusy;
        connection.registry.refuse(id, busy);
        connection.assert_refused(client(3), 9, busy);
    }

    #[test]
    fn handles_are_unique_and_never_zero() {
        let connection = Connection::new();
        let registry = &connection.registry;
        let open = |count| -> Vec<u32> {
            let id = registry.register(pending(1, 1));
            let opened = registry.subscribe(id, count, |_| frame()).unwrap();
            opened.iter().map(|(handle, _)| handle.as_u32()).collect()
        };
        assert_eq!(open(3), [1, 2, 3]);

        // After the last number, it starts again and skips the ones that are still open.
        registry.unsubscribe(AdsNotificationHandle::new(2));
        registry.lock().last_handle = u32::MAX - 1;
        assert_eq!(open(3), [u32::MAX, 2, 4]);
    }

    #[test]
    fn a_client_can_only_end_its_own_subscriptions() {
        let connection = Connection::new();
        let registry = &connection.registry;
        let notifier = connection.subscribe(client(1));
        let handle = notifier.handle();

        assert!(!registry.unsubscribe_client(handle, client(2), 5));
        assert!(connection.sent().is_empty());
        assert!(notifier.is_open());

        assert!(registry.unsubscribe_client(handle, client(1), 5));
        let answer = header(&connection.answer());
        assert_eq!(answer.command_id(), AdsCommand::AdsDeleteDeviceNotification);
        assert_eq!(
            (answer.invoke_id(), answer.error_code()),
            (5, AdsReturnCode::Ok)
        );
        assert!(!notifier.is_open());
    }

    #[test]
    fn a_client_that_is_gone_loses_only_its_own_subscriptions() {
        let connection = Connection::new();
        let (a, b, other) = (
            connection.subscribe(client(1)),
            connection.subscribe(client(1)),
            connection.subscribe(client(2)),
        );
        let mut removed = connection.registry.remove_client(client(1));
        removed.sort_by_key(|handle| handle.as_u32());
        assert_eq!(removed, [a.handle(), b.handle()]);
        assert!(other.is_open());
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn a_shutdown_tells_everyone_and_closes_the_port_last() {
        let connection = Connection::new();
        let registry = &connection.registry;
        let answered = registry.register(pending(1, 1));
        registry.register(pending(1, 2));
        let notifier = connection.subscribe(client(3));
        registry.answer(answered, frame()).unwrap();
        notifier.notify([1]).unwrap();

        registry.shutdown(AmsPort::new(26777));
        let sent = connection.sent();
        assert_eq!(sent.len(), 4);
        assert_eq!(sent[0], frame());

        // The last sample is empty, which ends the subscription.
        let handle = notifier.handle().as_u32();
        let last = vec![(handle, vec![1]), (handle, vec![])];
        assert_eq!(samples(&sent[1]), (client(3), last));
        let aborted = header(&sent[2]);
        assert_eq!(aborted.error_code(), AdsReturnCode::AdsErrDeviceAborted);
        assert_eq!(aborted.invoke_id(), 2);
        assert_eq!(sent[3], PortCloseRequest::new(26777).into_frame());
    }

    #[test]
    fn nothing_is_sent_after_a_shutdown() {
        let connection = Connection::new();
        let registry = &connection.registry;
        let notifier = connection.subscribe(client(1));
        registry.shutdown(AmsPort::new(26777));
        connection.sent();

        registry.shutdown(AmsPort::new(26777));
        registry.close();
        let id = registry.register(pending(1, 1));
        assert!(!registry.is_pending(id));
        assert!(matches!(
            registry.answer(id, frame()),
            Err(crate::Error::Disconnected)
        ));
        assert!(matches!(
            notifier.notify([1]),
            Err(crate::Error::Disconnected)
        ));
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn a_lost_writer_ends_everything() {
        let (tx, queue) = channel();
        let registry = Registry::new(tx);
        let (a, b) = (
            registry.register(pending(1, 1)),
            registry.register(pending(1, 2)),
        );
        drop(queue);

        assert!(matches!(
            registry.answer(a, frame()),
            Err(crate::Error::Disconnected)
        ));
        assert!(!registry.is_pending(b));
    }

    #[test]
    fn the_registry_closes_when_the_reader_ends() {
        let connection = Connection::new();
        let id = connection.registry.register(pending(1, 1));
        drop(CloseOnDrop(connection.registry.clone()));
        assert!(!connection.registry.is_pending(id));
        connection.assert_refused(client(1), 1, AdsReturnCode::AdsErrDeviceAborted);
    }
}
