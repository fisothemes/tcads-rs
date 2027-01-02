use super::AdsDeviceRouter;
use super::app::App;
use super::subscribe::Feed;
use crate::devices::tokio::AdsDevice;
use crate::tasks::{AdsRequest, Notifier};
use std::collections::VecDeque;
use std::collections::hash_map::{Entry, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tcads_core::{AdsNotificationHandle, AmsAddr};
use tokio::task::AbortHandle;

/// Answers the requests that `device` receives with the handlers of `router`, until the connection
/// ends.
///
/// To stop it, call [`shutdown`](crate::devices::ads_device::ShutdownToken::shutdown) on a
/// [`shutdown_token`](AdsDevice::shutdown_token) that you took from the device before.
///
/// When it returns, requests that still wait are not handled any more. Handlers that are already
/// running carry on until they are done, but their clients do not get the answer. Subscriptions end.
///
/// # Errors
///
/// - [`Error::Setup`](crate::Error::Setup) if the router has a mistake, before the first request is
///   answered.
/// - The error that ended the connection, as in [`AdsDevice::join`]. If the router closed it
///   normally, this is `Ok`.
pub async fn serve(mut device: AdsDevice, router: AdsDeviceRouter) -> crate::Result<()> {
    let app = Arc::new(router.finish()?);
    let clients = Clients::default();
    let subscriptions = &clients.1;

    while let Ok(request) = device.recv().await {
        let Some(client) = client(&request) else {
            if let AdsRequest::NotificationClosed { handle, .. } = request {
                subscriptions.stop(handle);
            }
            continue;
        };
        if app.is_concurrent(&request) {
            let (app, subscriptions) = (app.clone(), subscriptions.clone());
            tokio::spawn(async move { app.answer(request, &subscriptions).await });
        } else if let Some(first) = clients.0.add(client, request) {
            let (app, queues) = (app.clone(), clients.0.clone());
            tokio::spawn(work(app, queues, subscriptions.clone(), client, first));
        }
    }
    device.join().await
}

/// Handles the requests of one client one after the other, until none is waiting.
async fn work(
    app: Arc<App>,
    queues: Queues,
    subscriptions: Subscriptions,
    client: AmsAddr,
    first: AdsRequest,
) {
    let mut next = Some(first);
    while let Some(request) = next {
        // The only error is a lost connection. Then `serve` ends and empties the queues.
        let _ = app.answer(request, &subscriptions).await;
        next = queues.next(client);
    }
}

/// The client that waits for an answer. `None` for events.
fn client(request: &AdsRequest) -> Option<AmsAddr> {
    Some(match request {
        AdsRequest::ReadDeviceInfo(responder) => responder.target(),
        AdsRequest::Read { responder, .. } => responder.target(),
        AdsRequest::Write { responder, .. } => responder.target(),
        AdsRequest::ReadWrite { responder, .. } => responder.target(),
        AdsRequest::ReadState(responder) => responder.target(),
        AdsRequest::WriteControl { responder, .. } => responder.target(),
        AdsRequest::AddNotification { responder, .. } => responder.target(),
        AdsRequest::SumRead { responder, .. } => responder.target(),
        AdsRequest::SumWrite { responder, .. } => responder.target(),
        AdsRequest::SumReadWrite { responder, .. } => responder.target(),
        AdsRequest::SumAddNotification { responder, .. } => responder.target(),
        AdsRequest::RouterState(_) | AdsRequest::NotificationClosed { .. } => return None,
    })
}

/// The waiting requests of each client. A client is in here as long as a task works for it.
#[derive(Clone, Default)]
struct Queues(Arc<Mutex<HashMap<AmsAddr, VecDeque<AdsRequest>>>>);

impl Queues {
    /// Adds a request. Returns it if no task works for this client yet.
    fn add(&self, client: AmsAddr, request: AdsRequest) -> Option<AdsRequest> {
        match self.lock().entry(client) {
            Entry::Occupied(mut queue) => {
                queue.get_mut().push_back(request);
                None
            }
            Entry::Vacant(client) => {
                client.insert(VecDeque::new());
                Some(request)
            }
        }
    }

    /// The next request of a client. If there is none, its task has to end.
    fn next(&self, client: AmsAddr) -> Option<AdsRequest> {
        let mut queues = self.lock();
        let next = queues.get_mut(&client)?.pop_front();
        if next.is_none() {
            queues.remove(&client);
        }
        next
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<AmsAddr, VecDeque<AdsRequest>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The tasks that send samples. `None` after the connection ended.
#[derive(Clone)]
pub struct Subscriptions(Arc<Mutex<Option<Tasks>>>);

/// A subscription has no task for a moment, while it starts.
type Tasks = HashMap<AdsNotificationHandle, Option<AbortHandle>>;

impl Subscriptions {
    /// Starts a task that sends the samples of `feed`.
    pub fn start(&self, notifier: Notifier, feed: Feed, length: u32) {
        let handle = notifier.handle();
        match self.lock().as_mut() {
            Some(tasks) => tasks.insert(handle, None),
            None => return,
        };
        // From here on, `stop` finds the subscription. Before, the client may have ended it already.
        let ended = OnDrop(self.clone(), handle);
        if !notifier.is_open() {
            return;
        }

        let task = tokio::spawn(async move {
            let _ended = ended;
            feed.run(notifier, length).await;
        });
        let mut tasks = self.lock();
        match tasks.as_mut().and_then(|tasks| tasks.get_mut(&handle)) {
            Some(slot) => *slot = Some(task.abort_handle()),
            // It was stopped in the meantime, or has ended by itself.
            None => task.abort(),
        }
    }

    /// Stops sending samples, because the subscription ended.
    fn stop(&self, handle: AdsNotificationHandle) {
        let task = self.lock().as_mut().and_then(|tasks| tasks.remove(&handle));
        if let Some(task) = task.flatten() {
            task.abort();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Tasks>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for Subscriptions {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Some(Tasks::new()))))
    }
}

/// Removes a subscription when its task ends, also if it panics.
struct OnDrop(Subscriptions, AdsNotificationHandle);

impl Drop for OnDrop {
    fn drop(&mut self) {
        self.0.stop(self.1);
    }
}

/// Empties the queues and ends the subscriptions when [`serve`] ends, also if its future is dropped.
#[derive(Default)]
struct Clients(Queues, Subscriptions);

impl Drop for Clients {
    fn drop(&mut self) {
        // The requests are dropped after the lock is free, because each of them sends an answer.
        let waiting = std::mem::take(&mut *self.0.lock());
        drop(waiting);
        let tasks = self.1.lock().take();
        for task in tasks.into_iter().flat_map(Tasks::into_values).flatten() {
            task.abort();
        }
    }
}
