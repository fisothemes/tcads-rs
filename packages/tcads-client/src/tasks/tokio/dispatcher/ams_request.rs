use super::AmsRequestDispatchKey;
use crate::tasks::QueuedFrame;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use tcads_core::AmsFrame;
use tcads_core::InvokeId;
use tokio::sync::Mutex;
use tokio::sync::mpsc::{self, UnboundedReceiver as Receiver, UnboundedSender as Sender};

/// Tracks pending requests and dispatches frames to the writer task.
///
/// See the [blocking equivalent](crate::tasks::blocking::AmsRequestDispatcher) for
/// full design documentation. The tokio variant is identical in shape, and the only
/// differences are [`tokio::sync::Mutex`] for async-safe locking and [`tokio::sync::mpsc`] channels.
pub struct AmsRequestDispatcher {
    /// Pending ADS command responses, keyed by [invoke ID](InvokeId).
    ads: StdMutex<HashMap<InvokeId, Sender<AmsFrame>>>,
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
            net_id: Mutex::new(VecDeque::new()),
            ads: StdMutex::new(HashMap::new()),
            write_tx,
            closed: AtomicBool::new(false),
        }
    }

    /// Registers a waiter, enqueues the frame for writing, and returns the response receiver.
    pub async fn dispatch(
        &self,
        key: AmsRequestDispatchKey,
        frame: AmsFrame,
    ) -> Result<Receiver<AmsFrame>, crate::Error> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.register(key, tx).await?;
        self.write_tx.send(frame.into())?;
        Ok(rx)
    }

    /// Sends an ADS command for a caller that waits for the answer, see [`Call`].
    pub fn call(&self, id: InvokeId, frame: AmsFrame) -> crate::Result<Call<'_>> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut ads = self.lock_ads();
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

    /// Called by the reader task to complete a pending request.
    ///
    /// The response is ignored if its caller is gone, for example after a timeout.
    pub async fn complete(&self, key: AmsRequestDispatchKey, frame: AmsFrame) -> crate::Result<()> {
        if let Some(tx) = self.take(key).await {
            let _ = tx.send(frame);
        }
        Ok(())
    }

    /// Sends a `frame` directly to the writer task without registering a response waiter.
    ///
    /// Use this for frames where no response is expected i.e.
    /// [`PortClose`](tcads_core::protocol::PortCloseRequest). For all other frames
    /// use [`dispatch`](Self::dispatch), which registers a waiter before sending to
    /// close the window between send and response arrival.
    ///
    /// Returns [`Err`] if the writer channel is already closed. Callers should
    /// generally ignore this error since the goal (closing the connection) is already achieved.
    pub fn send_only(&self, frame: AmsFrame) -> crate::Result<()> {
        self.write_tx.send(frame.into())?;
        Ok(())
    }

    /// Clears all pending requests, waking blocked callers with a disconnected error.
    ///
    /// Dropping the senders causes all waiting [`rx.recv()`](Receiver::recv) calls
    /// to return [`None`], which maps to [`Error::Disconnected`](crate::Error::Disconnected).
    pub async fn clear(&self) {
        self.port_connect.lock().await.clear();
        self.net_id.lock().await.clear();
        self.lock_ads().clear();
    }

    /// Clears all pending requests like [`clear`](Self::clear), and refuses new ones.
    ///
    /// Called when the reader ends. After that nothing is left to complete a request, so a new one
    /// would never be answered. [`dispatch`](Self::dispatch) returns
    /// [`Error::Disconnected`](crate::Error::Disconnected) from then on.
    pub async fn close(&self) {
        // Set before clearing. A request that `register` adds at the same time is either cleared
        // here, or sees this and is refused.
        self.closed.store(true, Ordering::SeqCst);
        self.clear().await;
    }

    /// Not an async lock, so that dropping a [`Call`] can use it. Never held across an await.
    fn lock_ads(&self) -> MutexGuard<'_, HashMap<InvokeId, Sender<AmsFrame>>> {
        self.ads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns [`Error::Disconnected`](crate::Error::Disconnected) once closed. Must be called
    /// with the lock held that the request is added under.
    fn check_open(&self) -> crate::Result<()> {
        match self.closed.load(Ordering::SeqCst) {
            true => Err(crate::Error::Disconnected),
            false => Ok(()),
        }
    }

    async fn register(
        &self,
        key: AmsRequestDispatchKey,
        sender: Sender<AmsFrame>,
    ) -> crate::Result<()> {
        match key {
            AmsRequestDispatchKey::PortConnect => {
                let mut port_connect = self.port_connect.lock().await;
                self.check_open()?;
                port_connect.push_back(sender);
            }
            AmsRequestDispatchKey::GetLocalNetId => {
                let mut net_id = self.net_id.lock().await;
                self.check_open()?;
                net_id.push_back(sender);
            }
            AmsRequestDispatchKey::AdsCommand(id) => {
                let mut ads = self.lock_ads();
                self.check_open()?;
                ads.insert(id, sender);
            }
        }
        Ok(())
    }

    async fn take(&self, key: AmsRequestDispatchKey) -> Option<Sender<AmsFrame>> {
        match key {
            AmsRequestDispatchKey::PortConnect => self.port_connect.lock().await.pop_front(),
            AmsRequestDispatchKey::GetLocalNetId => self.net_id.lock().await.pop_front(),
            AmsRequestDispatchKey::AdsCommand(id) => self.lock_ads().remove(&id),
        }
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
    /// Returns [`Error::Disconnected`](crate::Error::Disconnected) if the connection ends first.
    pub async fn answer(mut self) -> crate::Result<AmsFrame> {
        self.rx.recv().await.ok_or(crate::Error::Disconnected)
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.dispatcher.lock_ads().remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::ams::AmsCommand;

    fn make_dispatcher() -> (AmsRequestDispatcher, Receiver<QueuedFrame>) {
        let (write_tx, write_rx) = mpsc::unbounded_channel();
        (AmsRequestDispatcher::new(write_tx), write_rx)
    }

    #[tokio::test]
    async fn dispatch_enqueues_frame_and_returns_receiver() {
        let (dispatcher, mut write_tx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);

        let mut rx = dispatcher
            .dispatch(AmsRequestDispatchKey::AdsCommand(1), frame.clone())
            .await
            .expect("dispatch should succeed");

        let sent = write_tx
            .recv()
            .await
            .expect("write_tx should have received frame");
        assert_eq!(sent.into_frame(), Some(frame));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn complete_routes_frame_to_waiting_caller() {
        let (dispatcher, _write_tx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);
        let response = AmsFrame::empty(AmsCommand::AdsCommand);

        let mut rx = dispatcher
            .dispatch(AmsRequestDispatchKey::AdsCommand(42), frame)
            .await
            .expect("dispatch should succeed");

        dispatcher
            .complete(AmsRequestDispatchKey::AdsCommand(42), response.clone())
            .await
            .expect("complete should succeed");

        assert_eq!(rx.recv().await.expect("should receive response"), response);
    }

    #[tokio::test]
    async fn clear_wakes_waiting_callers_with_error() {
        let (dispatcher, _write_tx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);

        let mut rx = dispatcher
            .dispatch(AmsRequestDispatchKey::AdsCommand(1), frame)
            .await
            .expect("dispatch should succeed");

        dispatcher.clear().await;

        assert!(rx.recv().await.is_none())
    }

    #[tokio::test]
    async fn netid_queue_handles_multiple_concurrent_callers() {
        let (dispatcher, _write_rx) = make_dispatcher();
        let frame = AmsFrame::empty(AmsCommand::GetLocalNetId);

        let mut rx1 = dispatcher
            .dispatch(AmsRequestDispatchKey::GetLocalNetId, frame.clone())
            .await
            .expect("first dispatch");
        let mut rx2 = dispatcher
            .dispatch(AmsRequestDispatchKey::GetLocalNetId, frame)
            .await
            .expect("second dispatch");

        let resp1 = AmsFrame::empty(AmsCommand::GetLocalNetId);
        let resp2 = AmsFrame::empty(AmsCommand::GetLocalNetId);

        dispatcher
            .complete(AmsRequestDispatchKey::GetLocalNetId, resp1.clone())
            .await
            .expect("complete should succeed");
        dispatcher
            .complete(AmsRequestDispatchKey::GetLocalNetId, resp2.clone())
            .await
            .expect("complete should succeed");

        assert_eq!(rx1.recv().await.unwrap(), resp1);
        assert_eq!(rx2.recv().await.unwrap(), resp2);
    }
}
