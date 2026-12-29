use super::shared;
use crate::devices::blocking::{AdsDevice, AdsDeviceExt};
use crate::notification::AdsNotification;
use crate::notification::channel::blocking::NotificationReceiver;
use crate::notification::guard::blocking::NotificationGuard;
use std::net::ToSocketAddrs;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use tcads_core::{
    AdsEvent, AdsEventChange, AdsNotificationAttrib, AdsNotificationHandle, AdsTransMode, AmsAddr,
    AmsNetId, AmsPort, IndexGroup, IndexOffset,
};

/// Reads and sends events of the TwinCAT 3 event logger, through its publisher on ADS port `132`.
///
/// Events are messages and alarms of PLC programs, C++ modules and TwinCAT itself. For the texts
/// that `ADSLOGSTR` writes, use [`AdsLogger`](crate::devices::blocking::AdsLogger) instead.
///
/// Beckhoff does not document this interface. It was worked out from the traffic of its own client
/// on TwinCAT 3.1.4026. Alarms can be read, confirmed and cleared, but not raised.
///
/// All clones share the same connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsEventLogger {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsEventLogger {
    /// Connects to the event logger (Port 132) of a specific `net_id` using the local AMS router.
    ///
    /// Use this when targeting a specific device on the same router that has a
    /// different AMS Net ID (e.g., a UMRT or a specific PLC instance connected to the
    /// local AMS Router).
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router.
    pub fn connect(
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout)?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state()?;
        Ok(device)
    }

    /// Connects to the event logger (Port 132) of the local AMS router at `127.0.0.1:48898`.
    ///
    /// Automatically discovers the local Net ID and targets `local_net_id:132`.
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router.
    ///
    /// # Note
    ///
    /// On Windows, connecting via `127.0.0.1` requires the `EnableAmsTcpLoopback`
    /// registry key to be set. This is enabled by default in TwinCAT 4024.5 and newer.
    pub fn connect_local(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout)?;
        let net_id = device.get_local_net_id()?;
        let device = Self::new(device, net_id);
        let _ = device.read_state()?;
        Ok(device)
    }

    /// Connects directly to the event logger (Port 132) of a remote AMS router without a local router.
    ///
    /// The `source` address must be pre-configured as a static route on the
    /// remote router. The `net_id` is the Net ID of the remote target.
    ///
    /// The [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// is **not** performed. See [`AdsDevice::connect_remote`] for details.
    pub fn connect_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect_remote(addr, source, timeout)?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state()?;
        Ok(device)
    }

    /// Creates an [`AdsEventLogger`] from an existing [`AdsDevice`] and router Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    /// `net_id` is used to construct the event logger target address (`net_id:132`).
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::EVENT_LOGGER_PUBLISHER),
        }
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub fn shutdown(&self) -> crate::Result<()> {
        self.device.shutdown()
    }

    /// Reads the alarms that are raised or still wait for their confirmation.
    pub fn get_active_alarms(&self) -> crate::Result<Vec<AdsEvent>> {
        let data = self.device.read(
            self.target,
            IndexGroup::EVENT_LOGGER_EVENTS,
            IndexOffset::EVENT_LOGGER_ACTIVE_ALARMS,
            shared::MAX_ALARMS_LEN,
        )?;

        shared::parse_active_alarms(&data)
    }

    /// Reads up to `max` logged events, the newest first.
    ///
    /// This asks the target for a buffer of 1 KiB for each event, so do not use more than needed. The
    /// target rejects a `max` of `0`.
    pub fn get_logged_events(&self, max: u32) -> crate::Result<Vec<AdsEvent>> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::EVENT_LOGGER_EVENTS,
            IndexOffset::EVENT_LOGGER_LOGGED_EVENTS,
            shared::logged_events_len(max),
            shared::build_logged_events_request(max),
        )?;

        shared::parse_logged_events(&data)
    }

    /// Reads the text of an event with its arguments filled in.
    ///
    /// `language` is a Windows language ID, e.g. `1033` for English and `1031` for German. Without a
    /// translation, the text comes in the language it was written in. Arguments that the text has no
    /// place for are added at its end.
    ///
    /// The target only has the texts of event classes that its project uses. For others, it answers with
    /// a text that says so.
    pub fn get_event_text(&self, event: &AdsEvent, language: u32) -> crate::Result<String> {
        let data = self.device.read_write(
            self.target,
            IndexGroup::EVENT_LOGGER_TEXT,
            IndexOffset::ZERO,
            shared::MAX_TEXT_LEN,
            shared::build_text_request(event, language),
        )?;

        shared::parse_text(&data)
    }

    /// Sends a message made with [`AdsEvent::new_message`].
    ///
    /// The target logs it and passes it on to everyone who listens for events, such as an HMI.
    pub fn send_message(&self, message: &AdsEvent) -> crate::Result<()> {
        self.control(shared::build_send_request(message))
    }

    /// Confirms an alarm from [`get_active_alarms`](Self::get_active_alarms) or a notification.
    ///
    /// Success only means that the target accepted the request, even if there is no such alarm.
    /// Subscribers get an [`AlarmConfirmed`](tcads_core::AdsEventChangeKind::AlarmConfirmed) when it
    /// happened.
    pub fn confirm_alarm(&self, alarm: &AdsEvent) -> crate::Result<()> {
        self.control(shared::build_confirm_request(alarm))
    }

    /// Confirms all alarms that wait for it, no matter who raised them.
    pub fn confirm_all_alarms(&self) -> crate::Result<()> {
        self.control(shared::build_confirm_all_request())
    }

    /// Clears an alarm, as if its cause was gone. See [`confirm_alarm`](Self::confirm_alarm) for what
    /// success means.
    ///
    /// Usually only the program that raised an alarm clears it. It can raise it again at any time.
    ///
    /// The target overwrites the JSON attribute and the arguments of the alarm with those of `alarm`, so
    /// pass it as you got it. Arguments the library cannot decode can get lost.
    pub fn clear_alarm(&self, alarm: &AdsEvent) -> crate::Result<()> {
        self.control(shared::build_clear_request(alarm))
    }

    /// Clears all alarms, no matter who raised them. See [`clear_alarm`](Self::clear_alarm).
    ///
    /// An alarm that waits for its confirmation stays active until it is confirmed, unless
    /// `reset_confirmation` is `true`.
    pub fn clear_all_alarms(&self, reset_confirmation: bool) -> crate::Result<()> {
        self.control(shared::build_clear_all_request(reset_confirmation))
    }

    fn control(&self, request: Vec<u8>) -> crate::Result<()> {
        self.device.write(
            self.target,
            IndexGroup::EVENT_LOGGER_CONTROL,
            IndexOffset::ZERO,
            request,
        )
    }

    /// Subscribes to new events.
    ///
    /// Returns a [`AdsEventReceiver`] that yields decoded [`AdsEventChange`] values wrapped in
    /// [`AdsNotification`]s.
    /// The subscription is cancelled automatically when the [`AdsEventReceiver`]
    /// is dropped, or explicitly via [`unsubscribe`](Self::unsubscribe).
    ///
    /// Multiple subscriptions can be active simultaneously.
    pub fn subscribe(&self) -> crate::Result<(AdsEventReceiver, AdsNotificationHandle)> {
        let (rx, handle) = self.device.add_notification(
            self.target,
            IndexGroup::EVENT_LOGGER_NOTIFICATIONS,
            IndexOffset::ZERO,
            AdsNotificationAttrib::new(
                shared::MAX_NOTIFICATION_LEN,
                AdsTransMode::ServerCycle,
                Duration::ZERO,
                Duration::ZERO,
            ),
        )?;

        let guard = NotificationGuard::new(handle, self.target, self.device.clone());

        Ok((AdsEventReceiver::new(rx, guard), handle))
    }

    /// Explicitly cancels a subscription by handle.
    ///
    /// The [`AdsEventReceiver`] associated with this handle will return
    /// [`Err(Error::Disconnected)`](crate::Error::Disconnected) on its next call.
    pub fn unsubscribe(&self, handle: AdsNotificationHandle) -> crate::Result<()> {
        self.device.delete_notification(self.target, handle)
    }
}

/// A receiver for decoded [`AdsEventChange`] values.
///
/// Wraps the raw ADS notification channel and decodes each sample into an
/// [`AdsNotification<AdsEventChange>`] on demand. The subscription is cancelled automatically
/// when this is dropped.
///
/// Heartbeats of the event logger, and notifications the library does not know, are left out. They do
/// count in [`AdsNotification::missed`].
///
/// Obtain one by calling [`AdsEventLogger::subscribe`].
pub struct AdsEventReceiver {
    rx: NotificationReceiver,
    guard: NotificationGuard,
    missed: AtomicU64,
}

impl AdsEventReceiver {
    /// Creates a new instance of the [`AdsEventReceiver`].
    pub fn new(rx: NotificationReceiver, guard: NotificationGuard) -> Self {
        Self {
            rx,
            guard,
            missed: AtomicU64::new(0),
        }
    }

    /// Returns the notification handle for this subscription.
    pub fn handle(&self) -> AdsNotificationHandle {
        self.guard.handle()
    }

    /// Changes how many unread samples are held, at least 1. See
    /// [`NotificationReceiver::set_limit`].
    pub fn set_limit(&self, limit: usize) {
        self.rx.set_limit(limit);
    }

    /// Returns `None` for a notification without an event, such as a heartbeat.
    fn decode(
        &self,
        notification: AdsNotification,
    ) -> crate::Result<Option<AdsNotification<AdsEventChange>>> {
        shared::decode(notification, &self.missed)
    }

    /// Blocks until the next event arrives.
    ///
    /// Returns [`Err`] when the subscription is cancelled or the connection
    /// is lost.
    pub fn recv(&self) -> crate::Result<AdsNotification<AdsEventChange>> {
        loop {
            if let Some(change) = self.decode(self.rx.recv()?)? {
                return Ok(change);
            }
        }
    }

    /// Blocks until the next event arrives or `timeout` elapses.
    ///
    /// Returns [`Err(Error::Timeout)`](crate::Error::Timeout) if the timeout expires,
    /// or [`Err(Error::Disconnected)`](crate::Error::Disconnected) if the subscription
    /// is cancelled or the connection is lost.
    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> crate::Result<AdsNotification<AdsEventChange>> {
        let start = Instant::now();
        loop {
            // Heartbeats must not extend the timeout.
            let left = timeout.saturating_sub(start.elapsed());
            if let Some(change) = self.decode(self.rx.recv_timeout(left)?)? {
                return Ok(change);
            }
        }
    }

    /// Returns the next event if one is immediately available, without blocking.
    ///
    /// Returns `Ok(None)` if no event is currently available,
    /// or [`Err(Error::Disconnected)`](crate::Error::Disconnected) if the
    /// subscription is cancelled or the connection is lost.
    pub fn try_recv(&self) -> crate::Result<Option<AdsNotification<AdsEventChange>>> {
        loop {
            match self.rx.try_recv() {
                Ok(notification) => {
                    if let Some(change) = self.decode(notification)? {
                        return Ok(Some(change));
                    }
                }
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err(crate::Error::Disconnected),
            }
        }
    }

    /// Returns an iterator that blocks on each call, yielding events
    /// until the subscription is cancelled or the connection is lost.
    pub fn iter(
        &self,
    ) -> impl Iterator<Item = crate::Result<AdsNotification<AdsEventChange>>> + '_ {
        std::iter::from_fn(move || match self.recv() {
            Err(crate::Error::Disconnected) => None,
            result => Some(result),
        })
    }

    /// Explicitly cancels the subscription, returning any error from the router.
    ///
    /// Dropping the receiver has the same effect but discards the result; prefer this
    /// when you want to know cancellation actually succeeded.
    pub fn unsubscribe(self) -> crate::Result<()> {
        self.guard.cancel()
    }
}

impl AdsDeviceExt for AdsEventLogger {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
