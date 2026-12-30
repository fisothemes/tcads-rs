use super::Registry;
use super::outgoing::SampleQueue;
use std::sync::Arc;
use tcads_core::{AdsNotificationHandle, AmsAddr, WindowsFileTime};

/// Sends notifications for one subscription. To send the samples of many subscriptions together,
/// use a [`NotificationBatch`](super::NotificationBatch).
///
/// You get one by answering [`AdsRequest::AddNotification`](super::AdsRequest::AddNotification)
/// with `ok`. When and how often to send is up to your server. The client's wishes are in the
/// request's [`AdsNotificationAttrib`](tcads_core::AdsNotificationAttrib).
///
/// A notifier can move to another thread, and several threads can share one through a reference
/// or an [`Arc`].
///
/// # When a Subscription Ends
///
/// - **You close or drop the notifier.** The client gets one sample without data, which is how
///   ADS says that a handle is no longer valid.
/// - **The client unsubscribes, or is gone.** You receive
///   [`AdsRequest::NotificationClosed`](super::AdsRequest::NotificationClosed). A client that
///   disappears without unsubscribing is only noticed when a sample to it comes back
///   undelivered.
/// - **The server shuts down.** Every client gets a sample without data.
///
/// After that, [`notify`](Self::notify) returns an error and no sample is sent.
///
/// # Queueing
///
/// Samples are queued and `notify` never waits for the connection. If you send faster than the
/// connection can carry, a subscription holds up to 10,000 unsent samples. After that, the oldest
/// one makes room for the new one, so the client always ends up with the latest value.
/// [`missed`](Self::missed) counts the dropped ones, and [`set_limit`](Self::set_limit) changes
/// how many are held.
///
/// # Example
///
/// Sends the value to every subscriber whenever a client writes it.
///
/// ```no_run
/// use tcads_server::devices::blocking::{AdsDevice, Notifier};
/// use tcads_server::tasks::blocking::AdsRequest;
///
/// let server = AdsDevice::bind(26777, None)?;
/// let mut value = vec![0u8; 4];
/// let mut notifiers: Vec<Notifier> = Vec::new();
///
/// for request in server.incoming() {
///     match request {
///         AdsRequest::AddNotification { responder, .. } => {
///             let notifier = responder.ok()?;
///             // Clients expect a first sample right after subscribing.
///             let _ = notifier.notify(&value);
///             notifiers.push(notifier);
///         }
///         AdsRequest::NotificationClosed { handle, .. } => {
///             notifiers.retain(|n| n.handle() != handle);
///         }
///         AdsRequest::Write { data, responder, .. } if !data.is_empty() => {
///             value = data;
///             responder.ok()?;
///             for notifier in &notifiers {
///                 let _ = notifier.notify(&value);
///             }
///         }
///         _ => {}
///     }
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[must_use = "dropping a notifier ends its subscription"]
pub struct Notifier {
    handle: AdsNotificationHandle,
    client: AmsAddr,
    registry: Registry,
    samples: Arc<SampleQueue>,
}

impl Notifier {
    pub(crate) fn new(
        handle: AdsNotificationHandle,
        client: AmsAddr,
        registry: Registry,
        samples: Arc<SampleQueue>,
    ) -> Self {
        Self {
            handle,
            client,
            registry,
            samples,
        }
    }

    /// The handle the client knows this subscription by. Unique per server device.
    pub fn handle(&self) -> AdsNotificationHandle {
        self.handle
    }

    /// The client that subscribed.
    pub fn client(&self) -> AmsAddr {
        self.client
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Whether the subscription is still open.
    ///
    /// It can end at any moment after this returns, so use it to stop a loop, not to predict
    /// whether [`notify`](Self::notify) will succeed.
    pub fn is_open(&self) -> bool {
        self.registry.is_subscribed(self.handle)
    }

    /// Sends `data` to the client, stamped with the current time.
    ///
    /// The client said how many bytes it expects in
    /// [`AdsNotificationAttrib::length`](tcads_core::AdsNotificationAttrib::length). How many
    /// you send is up to your server.
    ///
    /// # Samples can get lost
    ///
    /// `Ok` means that the sample is queued, not that it arrived. TwinCAT's router drops messages
    /// when too many wait to be delivered. Neither side gets an error, but TwinCAT's log has a
    /// `MailboxFull` warning with the client's port as the target.
    ///
    /// Samples for the same client that are still waiting to be sent are merged into one message,
    /// so normal use stays well below that. In tests against a local router, samples got lost with
    /// a call every 20 µs or faster, and none did with a call every 50 µs. Some also got lost in a
    /// burst of 10 MB or more. A PC with a very busy CPU can lose samples sooner. For fast data,
    /// collect the samples and send a [`NotificationBatch`](super::NotificationBatch) every
    /// millisecond or slower.
    ///
    /// # Errors
    ///
    /// - [`Error::NotificationClosed`](crate::Error::NotificationClosed) if the subscription has
    ///   ended. The server and its other subscriptions carry on.
    /// - [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    /// - [`Error::EmptyNotification`](crate::Error::EmptyNotification) if `data` is empty, because
    ///   the client would read that as the end of the subscription.
    ///
    /// # Panics
    ///
    /// If the frame would be larger than [`AMS_FRAME_MAX_LEN`](tcads_core::AMS_FRAME_MAX_LEN).
    pub fn notify(&self, data: impl AsRef<[u8]>) -> crate::Result<()> {
        self.notify_at(WindowsFileTime::now(), data)
    }

    /// Sends `data` to the client, stamped with `timestamp`.
    ///
    /// Use this when the data was captured earlier, or to give several clients the same
    /// timestamp for one change. See [`notify`](Self::notify) for the errors, and for when samples
    /// can get lost.
    pub fn notify_at(
        &self,
        timestamp: WindowsFileTime,
        data: impl AsRef<[u8]>,
    ) -> crate::Result<()> {
        let data = data.as_ref();
        if data.is_empty() {
            return Err(crate::Error::EmptyNotification);
        }

        self.registry.publish(self.handle, timestamp, data.to_vec())
    }

    /// How many samples of this subscription were dropped so far, because they were queued faster
    /// than the connection could carry them.
    ///
    /// Only counts samples that this server dropped. TwinCAT's router can drop samples too, and
    /// nothing tells the server about those. See [`notify`](Self::notify).
    pub fn missed(&self) -> u64 {
        self.samples.missed()
    }

    /// Changes how many unsent samples are held, at least 1. The default is 10,000.
    ///
    /// When there are more, the oldest ones are dropped, and [`missed`](Self::missed) counts them.
    pub fn set_limit(&self, limit: usize) {
        self.samples.set_limit(limit);
    }

    /// Ends the subscription and tells the client with a sample without data. Does nothing if it
    /// has already ended. Dropping the notifier does the same.
    pub fn close(self) {}
}

impl Drop for Notifier {
    fn drop(&mut self) {
        self.registry.unsubscribe(self.handle);
    }
}

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use crate::Error;
    use crate::tasks::test_util::{Connection, client, samples};
    use tcads_core::WindowsFileTime;
    use tcads_core::protocol::AdsDeviceNotification;

    #[test]
    fn notify_sends_to_the_client_that_subscribed() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(7));
        assert_eq!(notifier.client(), client(7));
        assert!(notifier.is_open());

        let time = WindowsFileTime::from_raw(123);
        notifier.notify_at(time, [1, 2]).unwrap();
        let frame = connection.answer();
        let expected = vec![(notifier.handle().as_u32(), vec![1, 2])];
        assert_eq!(samples(&frame), (client(7), expected));
        let notification = AdsDeviceNotification::try_from(&frame).unwrap();
        assert_eq!(notification.iter_samples().next().unwrap().0, time);
    }

    /// A client reads an empty sample as the end of its subscription.
    #[test]
    fn an_empty_sample_is_refused() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(1));
        assert!(matches!(notifier.notify([]), Err(Error::EmptyNotification)));
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn dropping_or_closing_a_notifier_ends_the_subscription() {
        let connection = Connection::new();
        for end in [drop, |notifier: super::Notifier| notifier.close()] {
            let notifier = connection.subscribe(client(1));
            let handle = notifier.handle();
            notifier.notify([1]).unwrap();
            end(notifier);

            assert!(!connection.registry.is_subscribed(handle));
            let handle = handle.as_u32();
            let expected = vec![(handle, vec![1]), (handle, vec![])];
            assert_eq!(samples(&connection.answer()), (client(1), expected));
        }
    }

    #[test]
    fn notify_fails_once_the_client_is_gone() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(1));
        connection.registry.remove_client(client(1));

        assert!(!notifier.is_open());
        assert!(matches!(
            notifier.notify([1]),
            Err(Error::NotificationClosed)
        ));
        // The client is not told, because it is gone.
        drop(notifier);
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn unsent_samples_are_limited() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(1));
        notifier.set_limit(2);
        (1..=5).for_each(|value| notifier.notify([value]).unwrap());

        assert_eq!(notifier.missed(), 3);
        let handle = notifier.handle().as_u32();
        let expected = vec![(handle, vec![4]), (handle, vec![5])];
        assert_eq!(samples(&connection.answer()), (client(1), expected));
    }
}
