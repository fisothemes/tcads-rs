use super::AmsRequestDispatchKey;
use crate::tasks::QueuedFrame;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tcads_core::AmsFrame;
use tcads_core::InvokeId;

/// Tracks pending requests and dispatches frames to the writer thread.
///
/// The single entry point for sending an AMS request. [`AmsRequestDispatcher::dispatch`]
/// registers the caller's response channel, then forwards the frame to the writer.
/// When the reader thread receives a response, it calls [`AmsRequestDispatcher::complete`]
/// to route the frame back to the waiting caller.
pub struct AmsRequestDispatcher {
    /// Pending ADS command responses, keyed by [invoke ID](InvokeId).
    ads: Mutex<HashMap<InvokeId, Sender<AmsFrame>>>,
    /// Pending [PortConnect](tcads_core::protocol::PortConnectResponse) responses.
    port_connect: Mutex<VecDeque<Sender<AmsFrame>>>,
    /// Pending [GetLocalNetId](tcads_core::protocol::GetLocalNetIdResponse) responses.
    net_id: Mutex<VecDeque<Sender<AmsFrame>>>,
    /// Channel to the writer thread.
    write_tx: Sender<QueuedFrame>,
    /// Set once the reader has ended.
    closed: AtomicBool,
}

impl AmsRequestDispatcher {
    /// Creates a new dispatcher with the given writer channel sender.
    pub fn new(write_tx: Sender<QueuedFrame>) -> Self {
        Self {
            port_connect: Mutex::new(VecDeque::new()),
            ads: Mutex::new(HashMap::new()),
            net_id: Mutex::new(VecDeque::new()),
            write_tx,
            closed: AtomicBool::new(false),
        }
    }

    /// Registers a waiter, enqueues the frame for writing, and returns the response receiver.
    pub fn dispatch(
        &self,
        key: AmsRequestDispatchKey,
        frame: AmsFrame,
    ) -> crate::Result<Receiver<AmsFrame>> {
        let (tx, rx) = mpsc::channel();
        self.register(key, tx)?;
        self.write_tx.send(frame.into())?;
        Ok(rx)
    }

    /// Sends an ADS command for a caller that waits for the answer, see [`Call`].
    pub fn call(&self, id: InvokeId, frame: AmsFrame) -> crate::Result<Call<'_>> {
        let (tx, rx) = mpsc::channel();
        let mut ads = self.ads.lock()?;
        self.check_open()?;
        ads.insert(id, tx);
        drop(ads);

        let call = Call {
            dispatcher: self,
            id,
            rx,
            caller: Arc::new(()),
        };
        let queued = QueuedFrame::for_caller(frame, &call.caller);
        self.write_tx.send(queued)?;
        Ok(call)
    }

    /// Called by the reader thread to complete a pending request.
    ///
    /// The response is ignored if its caller is gone, for example after a timeout.
    pub fn complete(&self, key: AmsRequestDispatchKey, frame: AmsFrame) -> crate::Result<()> {
        if let Some(tx) = self.take(key)? {
            let _ = tx.send(frame);
        }
        Ok(())
    }

    /// Sends a `frame` directly to the writer thread without registering a response waiter.
    ///
    /// Use this for frames where no response is expected i.e.
    /// [`PortClose`](tcads_core::protocol::PortCloseRequest). For all other frames
    /// use [`dispatch`](Self::dispatch), which registers a waiter before sending to
    /// close the window between send and response arrival.
    ///
    /// Returns [`Err`] if the writer channel is already closed, which means the
    /// connection is already gone. Callers should generally ignore this error
    /// since the goal (closing the connection) is already achieved.
    pub fn send_only(&self, frame: AmsFrame) -> crate::Result<()> {
        self.write_tx.send(frame.into())?;
        Ok(())
    }

    /// Clears all pending requests, waking blocked callers with a disconnected error.
    ///
    /// Dropping the senders causes all waiting [`rx.recv()`](Receiver::recv) calls
    /// to return [`Err`], which maps to [`Error::Disconnected`](crate::Error::Disconnected).
    pub fn clear(&self) -> crate::Result<()> {
        self.port_connect.lock()?.clear();
        self.ads.lock()?.clear();
        self.net_id.lock()?.clear();
        Ok(())
    }

    /// Clears all pending requests like [`clear`](Self::clear), and refuses new ones.
    ///
    /// Called when the reader ends. After that nothing is left to complete a request, so a new one
    /// would never be answered. [`dispatch`](Self::dispatch) returns
    /// [`Error::Disconnected`](crate::Error::Disconnected) from then on.
    pub fn close(&self) -> crate::Result<()> {
        // Set before clearing. A request that `register` adds at the same time is either cleared
        // here, or sees this and is refused.
        self.closed.store(true, Ordering::SeqCst);
        self.clear()
    }

    /// Returns [`Error::Disconnected`](crate::Error::Disconnected) once closed. Must be called
    /// with the lock held that the request is added under.
    fn check_open(&self) -> crate::Result<()> {
        match self.closed.load(Ordering::SeqCst) {
            true => Err(crate::Error::Disconnected),
            false => Ok(()),
        }
    }

    fn register(&self, key: AmsRequestDispatchKey, sender: Sender<AmsFrame>) -> crate::Result<()> {
        match key {
            AmsRequestDispatchKey::AdsCommand(id) => {
                let mut ads = self.ads.lock()?;
                self.check_open()?;
                ads.insert(id, sender);
            }
            AmsRequestDispatchKey::PortConnect => {
                let mut port_connect = self.port_connect.lock()?;
                self.check_open()?;
                port_connect.push_back(sender);
            }
            AmsRequestDispatchKey::GetLocalNetId => {
                let mut net_id = self.net_id.lock()?;
                self.check_open()?;
                net_id.push_back(sender);
            }
        }
        Ok(())
    }

    fn take(&self, key: AmsRequestDispatchKey) -> crate::Result<Option<Sender<AmsFrame>>> {
        let value = match key {
            AmsRequestDispatchKey::PortConnect => self.port_connect.lock()?.pop_front(),
            AmsRequestDispatchKey::GetLocalNetId => self.net_id.lock()?.pop_front(),
            AmsRequestDispatchKey::AdsCommand(id) => self.ads.lock()?.remove(&id),
        };

        Ok(value)
    }
}

/// An ADS command whose caller waits for the answer.
///
/// Dropping it means that the caller gave up, for example after a timeout. If the command was not
/// sent by then, it never is. If it was, its answer is ignored.
pub struct Call<'a> {
    dispatcher: &'a AmsRequestDispatcher,
    id: InvokeId,
    rx: Receiver<AmsFrame>,
    /// Only this has it, so the writer can tell when the caller is gone.
    caller: Arc<()>,
}

impl Call<'_> {
    /// Waits for the answer.
    ///
    /// Returns [`Error::Timeout`](crate::Error::Timeout) if it takes longer than `timeout`, and
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection ends first.
    pub fn answer(self, timeout: Option<Duration>) -> crate::Result<AmsFrame> {
        match timeout {
            Some(duration) => Ok(self.rx.recv_timeout(duration)?),
            None => Ok(self.rx.recv()?),
        }
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if let Ok(mut ads) = self.dispatcher.ads.lock() {
            ads.remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::ams::AmsCommand;

    fn make_dispatcher() -> (AmsRequestDispatcher, Receiver<QueuedFrame>) {
        let (write_tx, write_rx) = mpsc::channel();
        (AmsRequestDispatcher::new(write_tx), write_rx)
    }

    #[test]
    fn dispatch_enqueues_frame_and_returns_receiver() {
        let (dispatcher, write_rx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);

        let rx = dispatcher
            .dispatch(AmsRequestDispatchKey::AdsCommand(1), frame.clone())
            .expect("dispatch should succeed");

        let sent = write_rx.recv().expect("writer should receive frame");
        assert_eq!(sent.into_frame(), Some(frame));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn complete_routes_frame_to_waiting_caller() {
        let (dispatcher, _write_rx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);
        let response = AmsFrame::empty(AmsCommand::AdsCommand);

        let rx = dispatcher
            .dispatch(AmsRequestDispatchKey::AdsCommand(42), frame)
            .expect("dispatch should succeed");

        dispatcher
            .complete(AmsRequestDispatchKey::AdsCommand(42), response.clone())
            .expect("complete should succeed");

        assert_eq!(rx.recv().expect("should receive response"), response);
    }

    #[test]
    fn clear_wakes_waiting_callers_with_error() {
        let (dispatcher, _write_rx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);

        let rx = dispatcher
            .dispatch(AmsRequestDispatchKey::AdsCommand(1), frame)
            .expect("dispatch should succeed");

        dispatcher.clear().expect("clear should succeed");

        assert!(rx.recv().is_err());
    }

    #[test]
    fn netid_queue_handles_multiple_concurrent_callers() {
        let (dispatcher, _write_rx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::GetLocalNetId);

        let rx1 = dispatcher
            .dispatch(AmsRequestDispatchKey::GetLocalNetId, frame.clone())
            .expect("first dispatch");
        let rx2 = dispatcher
            .dispatch(AmsRequestDispatchKey::GetLocalNetId, frame)
            .expect("second dispatch");

        let resp1 = AmsFrame::empty(AmsCommand::GetLocalNetId);
        let resp2 = AmsFrame::empty(AmsCommand::GetLocalNetId);

        dispatcher
            .complete(AmsRequestDispatchKey::GetLocalNetId, resp1.clone())
            .expect("complete should succeed");
        dispatcher
            .complete(AmsRequestDispatchKey::GetLocalNetId, resp2.clone())
            .expect("complete should succeed");

        assert_eq!(rx1.recv().unwrap(), resp1);
        assert_eq!(rx2.recv().unwrap(), resp2);
    }
}
