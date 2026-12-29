use crate::devices::tokio::{AdsDevice, AdsDeviceExt};
use crate::notification::AdsNotification;
use crate::notification::channel::tokio::NotificationReceiver;
use crate::notification::guard::tokio::NotificationGuard;
use futures_core::Stream;
use std::net::ToSocketAddrs;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tcads_core::protocol::AdsLoggerWriteRequestOwned;
use tcads_core::{
    AdsNotificationAttrib, AdsNotificationHandle, AdsTransMode, AmsAddr, AmsNetId, AmsPort,
    IndexGroup, IndexOffset, LogEntry, LogMessageType, WindowsFileTime,
};
use tokio::sync::mpsc::error::TryRecvError;

/// An asynchronous [`AdsDevice`] client for the TwinCAT system logger on ADS port `100`.
///
/// # Thread Safety
///
/// [`AdsLogger`] is [`Clone`], so all clones share the same underlying connection.
/// It is also [`Send`] + [`Sync`], so multiple tasks can write or receive log
/// entries concurrently. Clean-up only happens when the last clone is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsLogger {
    device: AdsDevice,
    target: AmsAddr,
}

impl AdsLogger {
    /// Connects to the Logger (Port 100) of a specific `net_id` using the local AMS router.
    ///
    /// Use this when targeting a specific device on the same router that has a
    /// different AMS Net ID (e.g., a UMRT or a specific PLC instance connected to the
    /// local AMS Router).
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router
    pub async fn connect(
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects to the Logger (Port 100) of the local AMS router at `127.0.0.1:48898`.
    ///
    /// Automatically discovers the local Net ID and targets `local_net_id:100`.
    ///
    /// Performs a [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// to obtain a dynamically assigned source address from the local router.
    ///
    /// # Note
    ///
    /// On Windows, connecting via `127.0.0.1` requires the `EnableAmsTcpLoopback`
    /// registry key to be set. This is enabled by default in TwinCAT 4024.5 and newer.
    pub async fn connect_local(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let device = AdsDevice::connect(timeout).await?;
        let net_id = device.get_local_net_id().await?;
        let device = Self::new(device, net_id);
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Connects directly to the Logger of a remote AMS router without a local router.
    ///
    /// The `source` address must be pre-configured as a static route on the
    /// remote router. The `net_id` is the Net ID of the remote target.
    ///
    /// The [`PortConnect`](tcads_core::protocol::PortConnectRequest) handshake
    /// is **not** performed. See [`AdsDevice::connect_remote`] for details.
    pub async fn connect_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        net_id: impl Into<AmsNetId>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let device = AdsDevice::connect_remote(addr, source, timeout).await?;
        let device = Self::new(device, net_id.into());
        let _ = device.read_state().await?;
        Ok(device)
    }

    /// Creates an [`AdsLogger`] from an existing [`AdsDevice`] and router Net ID.
    ///
    /// Use this when sharing an existing connection with other device clients.
    /// `net_id` is used to construct the logger target address (`net_id:100`).
    pub fn new(device: AdsDevice, net_id: AmsNetId) -> Self {
        Self {
            device,
            target: AmsAddr::new(net_id, AmsPort::LOGGER),
        }
    }

    /// Shuts down the underlying connection.
    ///
    /// See [`AdsDevice::shutdown`] for more details.
    pub async fn shutdown(&self) {
        self.device.shutdown().await
    }

    /// Writes a log message to the TwinCAT logger using the current system time.
    ///
    /// `task_name` is encoded as Windows-1252 and truncated to
    /// [`MAX_TASK_NAME_LEN`](LogEntry::MAX_TASK_NAME_LEN) - 1 characters if it exceeds
    /// that limit.
    pub async fn write_log<A: AsRef<str>>(
        &self,
        message_type: LogMessageType,
        task_name: A,
        message: A,
    ) -> crate::Result<()> {
        self.write_entry(LogEntry::new(
            WindowsFileTime::now(),
            message_type,
            self.device.source().port(),
            task_name.as_ref().to_owned(),
            message.as_ref().to_owned(),
        ))
        .await
    }

    /// Writes a [`LogEntry`] to the TwinCAT logger.
    ///
    /// This replicates [`ADSLOGSTR`](https://infosys.beckhoff.com/content/1033/tcplclib_tc2_system/31033611.html)
    /// from Structured Text, sending an ADS Device Notification directly to port 100.
    ///
    /// Prefer [`write_log`](Self::write_log) for most use cases. Use this method
    /// when you need full control over the [`LogEntry`], such as providing an explicit
    /// timestamp via [`LogEntry::new`].
    ///
    /// `entry.sender` is encoded as Windows-1252 and truncated to
    /// [`MAX_TASK_NAME_LEN`](LogEntry::MAX_TASK_NAME_LEN) - 1 characters if it exceeds
    /// that limit.
    pub async fn write_entry(&self, entry: LogEntry) -> crate::Result<()> {
        let frame = AdsLoggerWriteRequestOwned::new(
            self.target(),
            self.device.source(),
            entry.timestamp(),
            entry.message_type(),
            entry.sender(),
            entry.message(),
            "",
        )
        .into();
        unsafe { self.device.write_frame_only(frame) }
    }

    /// Subscribes asynchronously to TwinCAT logger notifications.
    ///
    /// Returns a [`LogEntryReceiver`] that yields decoded [`LogEntry`] values wrapped in
    /// [`AdsNotification`]s.
    /// The subscription is cancelled automatically when the [`LogEntryReceiver`] is dropped.
    ///
    /// Multiple subscriptions can be active simultaneously.
    pub async fn subscribe(&self) -> crate::Result<(LogEntryReceiver, AdsNotificationHandle)> {
        let (rx, handle) = self
            .device
            .add_notification(
                self.target,
                IndexGroup::SYSTEM_LOGGER,
                IndexOffset::SYSTEM_LOGGER,
                AdsNotificationAttrib::new(
                    LogEntry::MAX_PAYLOAD_LEN,
                    AdsTransMode::ServerCycle,
                    Duration::ZERO,
                    Duration::ZERO,
                ),
            )
            .await?;

        let guard = NotificationGuard::new(handle, self.target, self.device.clone());

        Ok((LogEntryReceiver::new(rx, guard), handle))
    }

    /// Explicitly cancels a subscription by its handle.
    ///
    /// The [`LogEntryReceiver`] associated with this handle will return
    /// [`Err(Error::Disconnected)`](crate::Error::Disconnected) on its next call.
    pub async fn unsubscribe(&self, handle: AdsNotificationHandle) -> crate::Result<()> {
        self.device.delete_notification(self.target, handle).await
    }
}

/// An asynchronous receiver for decoded [`LogEntry`] values.
///
/// Wraps the raw ADS notification channel and decodes each sample into an
/// [`AdsNotification<LogEntry>`] on demand. The subscription is cancelled automatically
/// when this is dropped.
///
/// The notification's [`timestamp`](AdsNotification::timestamp) is when the logger
/// published the entry. The entry's own [`timestamp`](LogEntry::timestamp) is the time
/// its writer gave it, and the two can differ.
///
/// Obtain one by calling [`AdsLogger::subscribe`].
pub struct LogEntryReceiver {
    rx: NotificationReceiver,
    guard: NotificationGuard,
}

impl LogEntryReceiver {
    /// Creates a new instance of the [`LogEntryReceiver`].
    pub fn new(rx: NotificationReceiver, guard: NotificationGuard) -> Self {
        Self { rx, guard }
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

    fn decode(notification: AdsNotification) -> crate::Result<AdsNotification<LogEntry>> {
        notification.try_map(|data| {
            // The device ended the subscription.
            if data.is_empty() {
                return Err(crate::Error::Disconnected);
            }
            Ok(LogEntry::try_from(data.as_slice())?)
        })
    }

    /// Asynchronously awaits the next log entry.
    ///
    /// Returns [`Err(Error::Disconnected)`](crate::Error::Disconnected) when the
    /// subscription is cancelled or the connection is lost.
    ///
    /// # Note
    ///
    /// Unlike the blocking [`recv`](super::blocking::LogEntryReceiver::recv), this
    /// method requires `&mut self`, because only one task can wait for a sample at a time.
    pub async fn recv(&mut self) -> crate::Result<AdsNotification<LogEntry>> {
        let notification = self.rx.recv().await.ok_or(crate::Error::Disconnected)?;
        Self::decode(notification)
    }

    /// Returns the next log entry if one is immediately available, without awaiting.
    ///
    /// Returns `Ok(None)` if no sample is currently available,
    /// or [`Err(Error::Disconnected)`](crate::Error::Disconnected) if the
    /// subscription is cancelled or the connection is lost.
    pub fn try_recv(&mut self) -> crate::Result<Option<AdsNotification<LogEntry>>> {
        match self.rx.try_recv() {
            Ok(notification) => Ok(Some(Self::decode(notification)?)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(crate::Error::Disconnected),
        }
    }

    /// Explicitly cancels the subscription, returning any error from the router.
    ///
    /// Dropping the receiver has the same effect but discards the result; prefer this
    /// when you want to know cancellation actually succeeded.
    pub async fn unsubscribe(self) -> crate::Result<()> {
        self.guard.cancel().await
    }
}

impl Stream for LogEntryReceiver {
    type Item = crate::Result<AdsNotification<LogEntry>>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        match this.rx.poll_recv(cx) {
            Poll::Ready(Some(notification)) => Poll::Ready(match Self::decode(notification) {
                Err(crate::Error::Disconnected) => None,
                result => Some(result),
            }),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl AdsDeviceExt for AdsLogger {
    fn device(&self) -> &AdsDevice {
        &self.device
    }

    fn target(&self) -> AmsAddr {
        self.target
    }
}
