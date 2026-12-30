use crate::notification::AdsNotification;
use crate::notification::channel::tokio::NotificationReceiver;
use crate::notification::guard::tokio::NotificationGuard;
use crate::tasks::tokio::{
    AdsNotificationDispatcher, AmsRequestDispatchKey, AmsRequestDispatcher, AmsRequestWriter,
    AmsResponseReader, RouterNotificationDispatcher,
};
use futures_core::Stream;
use std::borrow::Borrow;
use std::fmt;
use std::future::Future;
use std::net::{SocketAddr, ToSocketAddrs};
#[cfg(unix)]
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use tcads_core::protocol::utils::parse_ads_frame;
use tcads_core::protocol::{
    AdsAddDeviceNotificationRequest, AdsAddDeviceNotificationResponse,
    AdsDeleteDeviceNotificationRequest, AdsDeleteDeviceNotificationResponse,
    AdsReadDeviceInfoRequest, AdsReadDeviceInfoResponse, AdsReadRequest, AdsReadResponse,
    AdsReadStateRequest, AdsReadStateResponse, AdsReadWriteRequestOwned, AdsReadWriteResponse,
    AdsWriteControlRequestOwned, AdsWriteControlResponse, AdsWriteRequestOwned, AdsWriteResponse,
    GetLocalNetIdRequest, GetLocalNetIdResponse, PortCloseRequest, PortConnectRequest,
    PortConnectResponse,
};
use tcads_core::{
    AdsCommand, AdsDeviceVersion, AdsError, AdsHeader, AdsNotificationAttrib,
    AdsNotificationHandle, AdsReturnCode, AdsState, AdsTransMode, AmsAddr, AmsCommand, AmsFrame,
    AmsNetId, DeviceState, IndexGroup, IndexOffset, InvokeId, RouterState,
    SumAddNotificationRequest, SumAddNotificationResponse, SumDeleteNotificationResponse,
    SumReadRequest, SumReadResponseOwned, SumReadWriteRequest, SumReadWriteResponseOwned,
    SumWriteRequest, SumWriteResponse,
};
#[cfg(unix)]
use tcads_io::tokio::UnixAmsStream;
use tcads_io::tokio::{AmsReader, AmsWriter, TcpAmsStream};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::UnboundedReceiver as Receiver;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{Semaphore, SemaphorePermit};

/// The most ADS commands that wait for an answer at once on one connection.
///
/// TwinCAT drops messages without an error when too many arrive together. In tests against a local
/// router, one connection could have about 400 on their way.
const MAX_IN_FLIGHT: usize = 256;

/// Shared state for an [`AdsDevice`] connection.
///
/// Held behind an [`Arc`] so all [`AdsDevice`] clones share the same connection.
/// Exposed as `pub` for power users who need direct access to the underlying
/// dispatchers to build custom device abstractions on top of the
/// same connection without going through the [`AdsDevice`] API.
///
/// # Lifetime
///
/// The reader and writer tasks are tied to the lifetime of this struct.
/// When the last [`AdsDevice`] clone is dropped, `AdsDeviceInner` drops, which
/// shuts the connection down as [`AdsDevice::shutdown`] does.
pub struct AdsDeviceInner {
    pub ams_requests: Arc<AmsRequestDispatcher>,
    pub ads_notifs: Arc<AdsNotificationDispatcher>,
    pub router_notifs: Arc<RouterNotificationDispatcher>,
    pub invoke_id: AtomicU32,
    pub timeout: Option<Duration>,
    source: AmsAddr,
    /// Has a permit for each command that may be in flight.
    in_flight: Semaphore,
}

impl Drop for AdsDeviceInner {
    fn drop(&mut self) {
        // The reader has a clone of the dispatcher, so without this the writer would never stop.
        // If `shutdown` was called before, the writer is gone or about to go, and ignores this.
        let frame = PortCloseRequest::new(self.source.port()).into_frame();
        let _ = self.ams_requests.send_only(frame);
    }
}

/// An async ADS client for communicating with TwinCAT devices.
///
/// `AdsDevice` manages a TCP connection to an AMS router and exposes all
/// standard ADS commands as async methods. It is designed to be used standalone
/// or as a building block for higher-level device abstractions.
///
/// # Connection
///
/// There are two ways to connect depending on whether an AMS router is
/// running on the client machine.
///
/// ### 1. Connecting via a local router
///
/// Use [`connect`](Self::connect) to auto-select the fastest available transport,
/// or [`connect_tcp`](Self::connect_tcp) / [`connect_uds`](Self::connect_uds) to require a
/// specific one. All three perform a [`PortConnect`](PortConnectRequest) handshake and receive a
/// dynamically assigned source address.
///
/// ```no_run
/// use tcads_client::devices::tokio::AdsDevice;
/// use std::time::Duration;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // Connect to the local router at 127.0.0.1:48898 or "/run/ams/tcsyssrv.ams.sock"
/// let device = AdsDevice::connect(Duration::from_secs(5)).await?;
///
/// // Connect to a router at a specific address using TCP
/// let device = AdsDevice::connect_tcp("192.168.1.50:48898", Duration::from_secs(5)).await?;
///
/// // On RT Linux or Tc/BSD connect a router at a specified path using a Unix Domain Socket
/// # #[cfg(unix)]
/// let device = AdsDevice::connect_uds("/run/ams/tcsyssrv.ams.sock", None).await?;
/// # Ok(())
/// # }
/// ```
///
/// ### 2. Connecting directly to a remote router
///
/// Use [`connect_remote`](Self::connect_remote) when no local router is
/// present. The source address must be pre-configured as a static route on
/// the remote router, see [`connect_remote`](Self::connect_remote) for
/// details.
///
/// ```no_run
/// use tcads_client::devices::tokio::AdsDevice;
/// use tcads_core::AmsAddr;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let source: AmsAddr = "192.168.1.10.1.1:32750".parse()?;
/// let device = AdsDevice::connect_remote("192.168.1.120:48898", source, None).await?;
/// # Ok(())
/// # }
/// ```
///
/// # Thread Safety
///
/// `AdsDevice` is [`Clone`], so all clones share the same underlying connection.
/// It is also [`Send`] + [`Sync`], so multiple tasks can issue ADS commands
/// concurrently. Responses are matched to their callers via Invoke ID with no
/// global lock on the connection.
///
/// At most 256 commands wait for an answer at once, because TwinCAT drops requests when too many
/// arrive together. Any further command waits for its turn, and that time counts towards the
/// timeout.
///
/// # Shutdown
///
/// Call [`shutdown`](AdsDevice::shutdown) to disconnect. Dropping the last
/// `AdsDevice` clone does the same. All pending callers receive
/// [`Error::Disconnected`](crate::Error::Disconnected), and notification
/// receivers are closed.
///
/// Dropping does not wait for the last frame to be sent, and it is lost if the
/// runtime stops first. The router then notices that the connection is gone.
#[derive(Clone)]
pub struct AdsDevice {
    inner: Arc<AdsDeviceInner>,
}

impl AdsDevice {
    /// Connects to the local AMS router at `127.0.0.1:48898` or `/run/ams/tcsyssrv.ams.sock`
    /// on Unix systems (Beckhoff RT Linux or Tc/BSD).
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake to obtain a
    /// dynamically assigned source address.
    ///
    /// On Unix, the Unix domain socket is tried first. If it does not exist or refuses the
    /// connection, TCP is used instead. Any other error is returned, such as a socket that you are
    /// not allowed to open.
    ///
    /// # Note
    ///
    /// On Windows, connecting via `127.0.0.1` requires the
    /// `EnableAmsTcpLoopback` registry key to be set. This is enabled by
    /// default in TwinCAT 4024.5 and newer.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_client::devices::tokio::AdsDevice;
    /// use std::time::Duration;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let device = AdsDevice::connect(Duration::from_secs(5)).await?;
    /// println!("Source: {}", device.source());
    /// device.shutdown().await;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn connect(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let timeout = timeout.into();

        #[cfg(unix)]
        match Self::connect_uds("/run/ams/tcsyssrv.ams.sock", timeout).await {
            Ok(device) => return Ok(device),
            Err(crate::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) => {}
            Err(e) => return Err(e),
        }

        Self::connect_tcp("127.0.0.1:48898", timeout).await
    }

    /// Connects to an AMS router at `addr` over TCP.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake to obtain a
    /// dynamically assigned source address.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_client::devices::tokio::AdsDevice;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let device = AdsDevice::connect_tcp("192.168.1.50:48898", None).await?;
    /// println!("Source: {}", device.source());
    /// device.shutdown().await;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn connect_tcp(
        addr: impl ToSocketAddrs,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let addr: SocketAddr = addr.to_socket_addrs()?.next().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "could not resolve address",
            )
        })?;
        let (reader, writer) = match timeout {
            Some(duration) => TcpAmsStream::connect_timeout(&addr, duration)
                .await?
                .into_split(),
            None => TcpAmsStream::connect(addr).await?.into_split(),
        };
        Self::new(reader, writer, AmsAddr::default(), timeout)
            .register()
            .await
    }

    /// Connects to a local AMS router over a Unix Domain Socket.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake to obtain a
    /// dynamically assigned source address.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_client::devices::tokio::AdsDevice;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let device = AdsDevice::connect_uds("/run/ams/tcsyssrv.ams.sock", None).await?;
    /// println!("Source: {}", device.source());
    /// device.shutdown().await;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Timeout
    ///
    /// Unlike the blocking variant, `timeout` here bounds **both** the socket
    /// connect and every subsequent ADS command round-trip, because
    /// [`UnixAmsStream::connect_timeout`] is async.
    #[cfg(unix)]
    pub async fn connect_uds(
        path: impl AsRef<Path>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let stream = match timeout {
            Some(duration) => UnixAmsStream::connect_timeout(path, duration).await?,
            None => UnixAmsStream::connect(path).await?,
        };
        let (reader, writer) = stream.into_split();
        Self::new(reader, writer, AmsAddr::default(), timeout)
            .register()
            .await
    }

    /// Connects directly to a remote AMS router without a local router.
    ///
    /// Use this when no AMS router is running on the client machine.
    ///
    /// The `source` address must be pre-configured as a static route on the
    /// remote router. The remote router identifies the client by the source
    /// address carried in each ADS AMS frame.
    ///
    /// # Note
    ///
    /// Frames from unrecognized source addresses will cause the router to close the TCP connection.
    ///
    /// The [`PortConnect`](PortConnectRequest) handshake is **not** performed.
    /// Remote routers do not support this command and will also close the TCP
    /// connection if they receive one.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_client::devices::tokio::AdsDevice;
    /// use tcads_core::AmsAddr;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// // Source must match the static route entry on the remote router
    /// let source: AmsAddr = "192.168.1.10.1.1:32750".parse()?;
    /// let device = AdsDevice::connect_remote("192.168.1.120:48898", source, None).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn connect_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let addr: SocketAddr = addr.to_socket_addrs()?.next().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "could not resolve address",
            )
        })?;
        let (reader, writer) = match timeout {
            Some(duration) => TcpAmsStream::connect_timeout(&addr, duration)
                .await?
                .into_split(),
            None => TcpAmsStream::connect(addr).await?.into_split(),
        };
        Ok(Self::new(reader, writer, source.into(), timeout))
    }

    /// Creates an [`AdsDevice`] from an already-split reader and writer.
    ///
    /// This is the low-level constructor intended for power users who need
    /// full control over the underlying transport to, for example, use a
    /// TLS stream, a Unix socket, or inject mock streams in tests.
    ///
    /// Unlike the `connect_*` constructors, `new` does **not** perform a
    /// `PortConnect` handshake. The caller is responsible for providing a
    /// valid `source` address.
    ///
    /// The `timeout` applies to all ADS command round-trips. Pass a
    /// [`Duration`] directly or `None` for no timeout.
    ///
    /// # Example
    ///
    /// ```no_run ignore
    /// use tcads_io::tokio::{AmsReader, AmsWriter};
    /// use tcads_client::devices::tokio::AdsDevice;
    /// use std::time::Duration;
    ///
    /// let reader = AmsReader::new(/* your reader */);
    /// let writer = AmsWriter::new(/* your writer */);
    /// let source = "192.168.1.10.1.1:32750".parse()?;
    /// let device = AdsDevice::new(reader, writer, source, Duration::from_secs(5));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new<R, W>(
        reader: AmsReader<R>,
        writer: AmsWriter<W>,
        source: AmsAddr,
        timeout: impl Into<Option<Duration>>,
    ) -> Self
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (write_tx, _) = AmsRequestWriter::spawn(writer);

        let ams_requests = Arc::new(AmsRequestDispatcher::new(write_tx));
        let ads_notifs = Arc::new(AdsNotificationDispatcher::new());
        let router_notifs = Arc::new(RouterNotificationDispatcher::new());

        AmsResponseReader::spawn(
            reader,
            Arc::clone(&ams_requests),
            Arc::clone(&ads_notifs),
            Arc::clone(&router_notifs),
        );

        Self {
            inner: Arc::new(AdsDeviceInner {
                ams_requests,
                ads_notifs,
                router_notifs,
                invoke_id: AtomicU32::new(1),
                timeout: timeout.into(),
                source,
                in_flight: Semaphore::new(MAX_IN_FLIGHT),
            }),
        }
    }

    /// Performs the `PortConnect` handshake of a new device, and stores the address it is given.
    async fn register(mut self) -> crate::Result<Self> {
        let source = self.port_connect().await?;
        Arc::get_mut(&mut self.inner)
            .expect("a new device has no clones")
            .source = source;
        Ok(self)
    }

    /// Gracefully shuts down the connection.
    ///
    /// Sends a [`PortClose`](PortCloseRequest) frame to the router. The writer
    /// task writes it and exits, closing the TCP write half. The router closes
    /// the connection, causing the reader task to hit EOF and clear all pending
    /// callers and notification subscribers.
    ///
    /// If the send fails (already disconnected) this returns silently meaning the
    /// connection is already gone.
    pub async fn shutdown(&self) {
        let port = self.source().port();
        let frame = PortCloseRequest::new(port).into_frame();
        let _ = self.inner.ams_requests.send_only(frame);
    }

    /// Returns the source [`AmsAddr`] currently assigned to this connection.
    pub fn source(&self) -> AmsAddr {
        self.inner.source
    }

    /// Queries the local AMS router's Net ID.
    ///
    /// # Warning
    ///
    /// This command is only supported by a local AMS router. Do not call this
    /// on a device created with [`connect_remote`](Self::connect_remote). The
    /// remote router does not support this command and will close the TCP
    /// connection, causing subsequent calls to return
    /// [`Error::Disconnected`](crate::Error::Disconnected).
    pub async fn get_local_net_id(&self) -> crate::Result<AmsNetId> {
        let frame = GetLocalNetIdRequest::into_frame();
        let answer = self.exchange(AmsRequestDispatchKey::GetLocalNetId, frame);
        let resp = GetLocalNetIdResponse::try_from(self.with_timeout(answer).await?)?;
        Ok(resp.net_id())
    }

    async fn port_connect(&self) -> crate::Result<AmsAddr> {
        let frame = PortConnectRequest::default().into_frame();
        let answer = self.exchange(AmsRequestDispatchKey::PortConnect, frame);
        let resp = PortConnectResponse::try_from(self.with_timeout(answer).await?)?;
        Ok(*resp.addr())
    }

    /// Subscribes to router state changes.
    ///
    /// Returns a [`Receiver`] that yields each [`RouterState`] transition.
    /// The receiver returns [`None`] when the connection is lost or all
    /// [`AdsDevice`] clones are dropped.
    pub async fn subscribe_router(&self) -> Receiver<RouterState> {
        self.inner.router_notifs.subscribe().await
    }

    /// Reads the device name and version from `target`.
    pub async fn read_device_info(
        &self,
        target: AmsAddr,
    ) -> crate::Result<(AdsDeviceVersion, String)> {
        let invoke_id = self.next_invoke_id();

        let frame = AdsReadDeviceInfoRequest::new(target, self.source(), invoke_id).into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsReadDeviceInfo, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, version, device_name) = AdsReadDeviceInfoResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok((version, device_name.as_str().into()))
    }

    /// Reads the ADS and device state of `target`.
    pub async fn read_state(&self, target: AmsAddr) -> crate::Result<(AdsState, DeviceState)> {
        let invoke_id = self.next_invoke_id();

        let frame = AdsReadStateRequest::new(target, self.source(), invoke_id).into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsReadState, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, ads_state, device_state) = AdsReadStateResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok((ads_state, device_state))
    }

    /// Changes the ADS and device state of `target`.
    ///
    /// If this returns [`Error::Timeout`](crate::Error::Timeout), the target may still have done it.
    pub async fn write_control(
        &self,
        target: AmsAddr,
        ads_state: AdsState,
        device_state: DeviceState,
        data: impl Into<Vec<u8>>,
    ) -> crate::Result<()> {
        let data = data.into();
        super::check_data_len(data.len())?;
        let invoke_id = self.next_invoke_id();

        let frame = AdsWriteControlRequestOwned::with_data(
            target,
            self.source(),
            invoke_id,
            ads_state,
            device_state,
            data,
        )
        .into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsWriteControl, false)?;
        Self::check_result(header.error_code())?;

        let err_code = AdsWriteControlResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok(())
    }

    /// Reads `length` bytes from `target` at `index_group` and `index_offset`.
    pub async fn read(
        &self,
        target: AmsAddr,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        length: u32,
    ) -> crate::Result<Vec<u8>> {
        super::check_data_len(length as usize)?;
        let invoke_id = self.next_invoke_id();

        let frame = AdsReadRequest::new(
            target,
            self.source(),
            invoke_id,
            index_group,
            index_offset,
            length,
        )
        .into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsRead, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, data) = AdsReadResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok(data.into())
    }

    /// Writes `data` to `target` at `index_group` and `index_offset`.
    ///
    /// If this returns [`Error::Timeout`](crate::Error::Timeout), the target may still have done it.
    pub async fn write(
        &self,
        target: AmsAddr,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        data: impl Into<Vec<u8>>,
    ) -> crate::Result<()> {
        let data = data.into();
        super::check_data_len(data.len())?;
        let invoke_id = self.next_invoke_id();

        let frame = AdsWriteRequestOwned::new(
            target,
            self.source(),
            invoke_id,
            index_group,
            index_offset,
            data,
        )
        .into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsWrite, false)?;
        Self::check_result(header.error_code())?;

        let err_code = AdsWriteResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok(())
    }

    /// Sends a combined read/write to `target` in a single round trip.
    ///
    /// Writes `write_data` then reads `read_length` bytes back.
    ///
    /// If this returns [`Error::Timeout`](crate::Error::Timeout), the target may still have done it.
    pub async fn read_write(
        &self,
        target: AmsAddr,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        read_length: u32,
        write_data: impl Into<Vec<u8>>,
    ) -> crate::Result<Vec<u8>> {
        let write_data = write_data.into();
        super::check_data_len(write_data.len())?;
        let invoke_id = self.next_invoke_id();

        let frame = AdsReadWriteRequestOwned::new(
            target,
            self.source(),
            invoke_id,
            index_group,
            index_offset,
            read_length,
            write_data,
        )
        .into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsReadWrite, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, data) = AdsReadWriteResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok(data.into())
    }

    /// Registers a device notification on `target`.
    ///
    /// Returns a [`NotificationReceiver`] and the [`AdsNotificationHandle`] assigned by the PLC. Each
    /// incoming sample arrives as an [`AdsNotification`] holding the sample's bytes and the
    /// timestamp the device stamped it with.
    ///
    /// The receiver returns [`None`] after [`delete_notification`](Self::delete_notification)
    /// is called, or when the router transitions to [`RouterState::Stop`] or [`RouterState::Removed`].
    ///
    /// A sample without data means that the device ended the subscription, for example because
    /// its handle became invalid. The receiver yields that sample, and then [`None`].
    ///
    /// The receiver holds up to 10,000 unread samples. If you read more slowly than they arrive, the
    /// oldest ones are dropped, see [`NotificationReceiver`].
    ///
    /// # Note
    ///
    /// The target device may fire an initial sample immediately upon registration.
    pub async fn add_notification(
        &self,
        target: AmsAddr,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        notif_attr: AdsNotificationAttrib,
    ) -> crate::Result<(NotificationReceiver, AdsNotificationHandle)> {
        let invoke_id = self.next_invoke_id();

        let frame = AdsAddDeviceNotificationRequest::new(
            target,
            self.source(),
            invoke_id,
            index_group,
            index_offset,
            notif_attr,
        )
        .into_frame();

        let (rx, frame) = self
            .with_timeout(async {
                // Register when it is our turn, so a call that gives up before that leaves
                // nothing behind.
                let _permit = self.wait_for_turn().await?;
                let rx = self.inner.ads_notifs.pre_register(invoke_id).await;
                let key = AmsRequestDispatchKey::AdsCommand(invoke_id);
                Ok((rx, self.exchange(key, frame).await?))
            })
            .await?;

        let (header, payload) =
            parse_ads_frame(&frame, AdsCommand::AdsAddDeviceNotification, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, handle) = AdsAddDeviceNotificationResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        // The reader task has already promoted the subscription under the
        // response's source address, before it read any further frames.
        // Remember that address so a delete sent to `target` finds it.
        self.inner
            .ads_notifs
            .record_route(target, *header.source())
            .await;
        self.inner
            .ads_notifs
            .claim(*header.source(), [handle])
            .await;

        Ok((rx, handle))
    }

    /// Deletes a device notification on `target`.
    ///
    /// The receiver obtained from [`add_notification`](Self::add_notification)
    /// will return [`None`] on its next [`recv`](NotificationReceiver::recv) call.
    pub async fn delete_notification(
        &self,
        target: AmsAddr,
        handle: AdsNotificationHandle,
    ) -> crate::Result<()> {
        let invoke_id = self.next_invoke_id();
        let frame =
            AdsDeleteDeviceNotificationRequest::new(target, self.source(), invoke_id, handle)
                .into_frame();

        let frame = self.send_and_wait(frame, invoke_id).await?;

        let (header, payload) =
            parse_ads_frame(&frame, AdsCommand::AdsDeleteDeviceNotification, false)?;
        Self::check_result(header.error_code())?;

        let err_code = AdsDeleteDeviceNotificationResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        self.inner.ads_notifs.remove(target, handle).await;

        Ok(())
    }
    /// Sends a fire-and-forget frame to the router.
    ///
    /// This method exists for unconventional ADS commands that do not follow the
    /// standard request/response pattern, such as
    /// [`AdsDeviceNotification`](AdsCommand::AdsDeviceNotification) frames
    /// written directly to the TwinCAT logger (port 100). For standard commands
    /// that expect a response, use the high-level methods on [`AdsDevice`].
    ///
    /// # Warning
    ///
    /// The frame is queued on the writer channel and sent as-is. No `InvokeId`
    /// is registered with the dispatcher, so **any reply the router sends will be
    /// silently dropped**.
    ///
    /// # Safety
    ///
    /// The caller must ensure the [`AmsFrame`] is correctly formed for the intended
    /// unconventional command. An incorrect frame such as; a malformed ADS header,
    /// wrong target address, or an invalid payload layout, can cause undefined
    /// behaviour in the remote TwinCAT runtime. This including crashes, silent data
    /// corruption, or unexpected state transitions that affect the entire PLC task
    pub unsafe fn write_frame_only(&self, frame: AmsFrame) -> crate::Result<()> {
        self.inner.ams_requests.send_only(frame)
    }

    /// Sends a frame and returns a [`Receiver`] for the matching response.
    ///
    /// This method exists for unconventional ADS commands that are not covered by
    /// the high-level API on [`AdsDevice`]. For standard commands, prefer the
    /// typed methods (e.g. [`read`](Self::read), [`write`](Self::write)) which
    /// handle `InvokeId` assignment, frame construction, and response parsing.
    /// For unconventional commands that never receive a response, use
    /// [`write_frame_only`](Self::write_frame_only) instead.
    ///
    /// # Errors
    ///
    /// Returns [`Err(Error::InvalidPayload)`](crate::Error::InvalidPayload) if the
    /// frame carries an [`AmsCommand`] variant that has no dispatch key (anything
    /// other than [`AdsCommand`](AmsCommand::AdsCommand), [`GetLocalNetId`](AmsCommand::GetLocalNetId),
    /// or [`PortConnect`](AmsCommand::PortConnect)).
    ///
    /// # Safety
    ///
    /// The caller must ensure the [`AmsFrame`] is correctly formed for the intended
    /// unconventional command. An incorrect frame such as; a malformed ADS header,
    /// wrong target address, or an invalid payload layout, can cause undefined
    /// behaviour in the remote TwinCAT runtime. This including crashes, silent data
    /// corruption, or unexpected state transitions that affect the entire PLC task.
    ///
    /// The caller is also responsible for ensuring the `InvokeId` embedded in the
    /// [`AdsHeader`] is unique among all in-flight requests on this connection.
    /// A duplicate `InvokeId` will cause the wrong caller to receive the response.
    ///
    /// The frame does not count towards the 256 commands that may be in flight at once.
    pub async unsafe fn write_frame(&self, frame: AmsFrame) -> crate::Result<Receiver<AmsFrame>> {
        let key = match frame.header().command() {
            AmsCommand::AdsCommand => {
                let (header, _) =
                    AdsHeader::parse_prefix(frame.payload()).map_err(AdsError::from)?;
                AmsRequestDispatchKey::AdsCommand(header.invoke_id())
            }
            AmsCommand::GetLocalNetId => AmsRequestDispatchKey::GetLocalNetId,
            AmsCommand::PortConnect => AmsRequestDispatchKey::PortConnect,
            _ => return Err(crate::Error::InvalidPayload),
        };

        self.inner.ams_requests.dispatch(key, frame).await
    }

    /// Returns a reference to the shared internal state and dispatchers of the ADS device.
    ///
    /// This method acts as an escape hatch for power users and library authors
    /// who need to build custom device abstractions (such as high-performance batch wrappers
    /// or custom protocol extensions) that share the same underlying TCP connection.
    ///
    /// By accessing [`AdsDeviceInner`], you can interact directly with the
    /// network request queues, notification routing tables, and the `InvokeId`
    /// generator without being constrained by the high-level request/response API.
    ///
    /// # Thread Safety
    ///
    /// All fields within [`AdsDeviceInner`] are heavily protected by atomic operations
    /// and thread-safe primitives (`Arc`, `RwLock`, channels). It is entirely safe
    /// to access and mutate the inner routing state concurrently across multiple threads.
    pub fn inner(&self) -> &AdsDeviceInner {
        &self.inner
    }

    /// Generates the next invoke ID used for an ADS request.
    ///
    /// This method acts as an escape hatch for power users and library authors
    /// who need to build custom device abstractions
    pub fn next_invoke_id(&self) -> InvokeId {
        self.inner.invoke_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Sends an ADS command when it is its turn, and waits for the answer.
    async fn send_and_wait(&self, frame: AmsFrame, invoke_id: InvokeId) -> crate::Result<AmsFrame> {
        self.with_timeout(async {
            let _permit = self.wait_for_turn().await?;
            self.inner
                .ams_requests
                .call(invoke_id, frame)?
                .answer()
                .await
        })
        .await
    }

    /// Waits until fewer than [`MAX_IN_FLIGHT`] commands are in flight. The caller counts as one
    /// until it drops the permit.
    async fn wait_for_turn(&self) -> crate::Result<SemaphorePermit<'_>> {
        let permit = self.inner.in_flight.acquire().await;
        permit.map_err(|_| crate::Error::Disconnected)
    }

    /// Sends a frame right away and waits for the answer.
    async fn exchange(
        &self,
        key: AmsRequestDispatchKey,
        frame: AmsFrame,
    ) -> crate::Result<AmsFrame> {
        let mut rx = self.inner.ams_requests.dispatch(key, frame).await?;
        rx.recv().await.ok_or(crate::Error::Disconnected)
    }

    async fn with_timeout<T>(
        &self,
        call: impl Future<Output = crate::Result<T>>,
    ) -> crate::Result<T> {
        match self.inner.timeout {
            Some(duration) => tokio::time::timeout(duration, call)
                .await
                .map_err(|_| crate::Error::Timeout)?,
            None => call.await,
        }
    }

    fn check_result(code: AdsReturnCode) -> crate::Result<()> {
        match code {
            AdsReturnCode::Ok => Ok(()),
            code => Err(code.into()),
        }
    }

    /// Sends multiple Read ADS requests to the PLC in a single network transaction.
    ///
    /// Returns a [`SumReadResponseOwned`] which lazily parses the network buffer. Iterating over
    /// the response yields a `Result<&[u8], AdsReturnCode>` for each requested variable,
    /// guaranteeing zero-copy data extraction and safe alignment even if individual variables fail.
    pub async fn read_multi<I, R>(
        &self,
        target: AmsAddr,
        requests: I,
    ) -> crate::Result<SumReadResponseOwned>
    where
        I: IntoIterator<Item = R>,
        I::IntoIter: ExactSizeIterator,
        R: Borrow<SumReadRequest>,
    {
        let requests = requests.into_iter();
        let n = requests.len() as u32;

        if requests.len() == 0 {
            return Ok(SumReadResponseOwned::new(vec![], requests.len()));
        }

        let mut expected_data_len = 0u64;
        let mut buf = Vec::with_capacity(n as usize * SumReadRequest::LENGTH);

        for req in requests {
            let req = req.borrow();
            req.write_to(&mut buf);
            expected_data_len += u64::from(req.length());
        }

        let read_len = super::sum_read_len(n as usize, expected_data_len)?;
        let resp = self
            .read_write(
                target,
                IndexGroup::SUM_READ_EX,
                IndexOffset::new(n),
                read_len,
                buf,
            )
            .await?;

        Ok(SumReadResponseOwned::new(resp, n as usize))
    }

    /// Sends multiple Write ADS requests to the PLC in a single network transaction.
    ///
    /// Iterating over the returned [`SumWriteResponse`] yields a `Result<(), AdsReturnCode>`
    /// for each variable, indicating whether the PLC successfully accepted the write payload.
    pub async fn write_multi<'a, I>(
        &self,
        target: AmsAddr,
        requests: I,
    ) -> crate::Result<SumWriteResponse>
    where
        I: IntoIterator<Item = SumWriteRequest<'a>>,
        I::IntoIter: ExactSizeIterator,
    {
        let requests = requests.into_iter();
        let n = requests.len();

        if n == 0 {
            return Ok(SumWriteResponse::empty());
        }

        let total_header_len = n * SumWriteRequest::HEADER_LENGTH;

        let mut buf = vec![0u8; total_header_len];

        for (i, req) in requests.enumerate() {
            let header_start = i * SumWriteRequest::HEADER_LENGTH;
            let header_end = header_start + SumWriteRequest::HEADER_LENGTH;

            buf[header_start..header_end].copy_from_slice(&req.header_to_bytes());
            buf.extend_from_slice(req.data());
        }

        let read_len = (n * AdsReturnCode::LENGTH) as u32;
        let resp = self
            .read_write(
                target,
                IndexGroup::SUM_WRITE,
                IndexOffset::new(n as u32),
                read_len,
                buf,
            )
            .await?;

        Ok(SumWriteResponse::new(resp).map_err(AdsError::from)?)
    }

    /// Sends an ADS read-write batch request to the PLC in a single network transaction.
    ///
    /// This is most commonly used to dynamically resolve multiple symbol names into
    /// handle integers using Index Group `0xF003` in a single round-trip.
    pub async fn read_write_multi<'a, I>(
        &self,
        target: AmsAddr,
        requests: I,
    ) -> crate::Result<SumReadWriteResponseOwned>
    where
        I: IntoIterator<Item = SumReadWriteRequest<'a>>,
        I::IntoIter: ExactSizeIterator,
    {
        let requests = requests.into_iter();
        let n = requests.len();

        if n == 0 {
            return Ok(SumReadWriteResponseOwned::new(vec![], 0));
        }

        let total_header_len = n * SumReadWriteRequest::HEADER_LENGTH;
        let mut expected_read_data_len = 0u64;

        let mut buf = vec![0u8; total_header_len];

        for (i, req) in requests.enumerate() {
            let header_start = i * SumReadWriteRequest::HEADER_LENGTH;
            let header_end = header_start + SumReadWriteRequest::HEADER_LENGTH;
            buf[header_start..header_end].copy_from_slice(&req.header_to_bytes());

            buf.extend_from_slice(req.write_data());

            expected_read_data_len += u64::from(req.read_length());
        }

        let read_len = super::sum_read_len(n, expected_read_data_len)?;
        let resp = self
            .read_write(
                target,
                IndexGroup::SUM_READ_WRITE,
                IndexOffset::new(n as u32),
                read_len,
                buf,
            )
            .await?;

        if resp.len() < n * 8 {
            return Err(crate::Error::InvalidPayload);
        }

        Ok(SumReadWriteResponseOwned::new(resp, n))
    }

    /// Registers a batch of variable notifications with the PLC simultaneously.
    ///
    /// This method is highly optimized for concurrency. It synchronizes directly with the
    /// background network thread to guarantee that no data samples are lost, even if the PLC
    /// begins streaming data before the response is fully processed.
    ///
    /// # Returns
    ///
    /// A vector containing a `Result` for every request.
    /// * **Success:** Yields the assigned [`AdsNotificationHandle`] and a dedicated [`NotificationReceiver`]
    ///   of [`AdsNotification`]s for that variable.
    /// * **Failure:** Yields an `AdsReturnCode`. The internal channel is automatically dropped,
    ///   preventing memory leaks.
    ///
    /// The receivers behave as those of [`add_notification`](Self::add_notification).
    pub async fn add_multi_notification<I, R>(
        &self,
        target: AmsAddr,
        requests: I,
    ) -> crate::Result<Vec<Result<(AdsNotificationHandle, NotificationReceiver), AdsReturnCode>>>
    where
        I: IntoIterator<Item = R>,
        I::IntoIter: ExactSizeIterator,
        R: Borrow<SumAddNotificationRequest>,
    {
        let requests = requests.into_iter();
        let n = requests.len();

        if n == 0 {
            return Ok(vec![]);
        }

        let invoke_id = self.next_invoke_id();
        let mut write_buf = Vec::with_capacity(n * SumAddNotificationRequest::LENGTH);
        for req in requests {
            req.borrow().write_to(&mut write_buf);
        }

        let expected_read_len = (n * 8) as u32;
        let frame = AdsReadWriteRequestOwned::new(
            target,
            self.source(),
            invoke_id,
            IndexGroup::SUM_ADD_NOTIFICATION,
            IndexOffset::new(n as u32),
            expected_read_len,
            write_buf,
        )
        .into_frame();

        let (receivers, frame) = self
            .with_timeout(async {
                let _permit = self.wait_for_turn().await?;
                let receivers = self.inner.ads_notifs.pre_register_batch(invoke_id, n).await;
                let key = AmsRequestDispatchKey::AdsCommand(invoke_id);
                Ok((receivers, self.exchange(key, frame).await?))
            })
            .await?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsReadWrite, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, data) = AdsReadWriteResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        let response = SumAddNotificationResponse::new(data)
            .map_err(|e| crate::Error::from(AdsError::from(e)))?;

        let parsed_results: Vec<Result<AdsNotificationHandle, AdsReturnCode>> =
            response.iter().collect();

        // The reader has already promoted the subscriptions, before it read any further frames.
        // Remember the address they were answered from, so a delete sent to `target` finds them.
        self.inner
            .ads_notifs
            .record_route(target, *header.source())
            .await;
        self.inner
            .ads_notifs
            .claim(*header.source(), parsed_results.iter().flatten().copied())
            .await;

        let final_output = receivers
            .into_iter()
            .zip(parsed_results)
            .map(|(rx, res)| res.map(|handle| (handle, rx)))
            .collect();

        Ok(final_output)
    }

    /// Deletes a batch of variable notifications from the PLC simultaneously.
    ///
    /// This method safely synchronizes with the background network thread. If the PLC
    /// successfully deletes a handle, the local routing channel is immediately closed,
    /// allowing any listening threads to safely terminate.
    pub async fn delete_multi_notifications<I, R>(
        &self,
        target: AmsAddr,
        handles: I,
    ) -> crate::Result<SumDeleteNotificationResponse>
    where
        I: IntoIterator<Item = R> + Clone,
        I::IntoIter: ExactSizeIterator,
        R: Borrow<AdsNotificationHandle>,
    {
        let handles_iter = handles.clone().into_iter();
        let n = handles_iter.len();

        if n == 0 {
            return Ok(SumDeleteNotificationResponse::empty());
        }

        let mut buf = Vec::with_capacity(n * 4);
        for handle in handles_iter {
            buf.extend_from_slice(&handle.borrow().to_bytes());
        }

        let resp_bytes = self
            .read_write(
                target,
                IndexGroup::SUM_DELETE_NOTIFICATION,
                IndexOffset::new(n as u32),
                (n * 4) as u32,
                buf,
            )
            .await?;

        let resp = SumDeleteNotificationResponse::new(resp_bytes)
            .map_err(|e| crate::Error::from(AdsError::from(e)))?;

        for (handle, result) in handles.into_iter().zip(resp.iter()) {
            if result.is_ok() {
                let _ = self.inner.ads_notifs.remove(target, *handle.borrow()).await;
            }
        }

        Ok(resp)
    }

    /// Subscribes to ADS State and Device State change notifications.
    ///
    /// This notification fires whenever the target PLC transitions between
    /// execution states (e.g. from `RUN` to `STOP` or `CONFIG`). Each change arrives
    /// with the timestamp the device stamped it with.
    pub async fn subscribe_state(
        &self,
        target: AmsAddr,
    ) -> crate::Result<(StateReceiver, AdsNotificationHandle)> {
        let (rx, notif_handle) = self
            .add_notification(
                target,
                IndexGroup::DEVICE_DATA,
                IndexOffset::ZERO,
                AdsNotificationAttrib::new(
                    4,
                    AdsTransMode::ServerOnChange,
                    Duration::ZERO,
                    Duration::ZERO,
                ),
            )
            .await?;

        let guard = NotificationGuard::new(notif_handle, target, self.clone());
        Ok((StateReceiver::new(rx, guard), notif_handle))
    }
}

/// A receiver for [`AdsState`] change notifications.
///
/// Each item is an [`AdsNotification`] holding the new state and the time the device
/// reported the change. The subscription is cancelled automatically when this is
/// dropped, or explicitly via [`unsubscribe`](Self::unsubscribe).
pub struct StateReceiver {
    rx: NotificationReceiver,
    guard: NotificationGuard,
}

impl StateReceiver {
    /// Creates a new instance of the [`StateReceiver`].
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

    fn decode(
        notification: AdsNotification,
    ) -> crate::Result<AdsNotification<(AdsState, DeviceState)>> {
        notification.try_map(|data| {
            // The device ended the subscription.
            if data.is_empty() {
                return Err(crate::Error::Disconnected);
            }
            if data.len() < 4 {
                return Err(AdsError::UnexpectedDataLength {
                    expected: 4,
                    got: data.len(),
                }
                .into());
            }

            let ads_state = AdsState::from_bytes([data[0], data[1]]);
            let device_state = DeviceState::from_le_bytes([data[2], data[3]]);

            Ok((ads_state, device_state))
        })
    }

    /// Await until state changes.
    ///
    /// Returns [`Err(Error::Disconnected)`](crate::Error::Disconnected) when the subscription
    /// ends or the connection is lost.
    pub async fn recv(&mut self) -> crate::Result<AdsNotification<(AdsState, DeviceState)>> {
        let notification = self.rx.recv().await.ok_or(crate::Error::Disconnected)?;
        Self::decode(notification)
    }

    /// Returns the new state if a change is immediately available, without blocking.
    pub fn try_recv(&mut self) -> crate::Result<Option<AdsNotification<(AdsState, DeviceState)>>> {
        match self.rx.try_recv() {
            Ok(notification) => Ok(Some(Self::decode(notification)?)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(crate::Error::Disconnected),
        }
    }

    /// Explicitly cancels the subscription.
    pub async fn unsubscribe(self) -> crate::Result<()> {
        self.guard.cancel().await
    }
}

impl Stream for StateReceiver {
    type Item = crate::Result<AdsNotification<(AdsState, DeviceState)>>;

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

/// A universal trait for high-level devices that represent a specific TwinCAT subsystem.
pub trait AdsDeviceExt: Send + Sync {
    /// Returns a reference to the underlying transport device.
    fn device(&self) -> &AdsDevice;

    /// Returns the target address for this device.
    fn target(&self) -> AmsAddr;

    /// Returns the local AMS net id of this device.
    ///
    /// See [`AdsDevice::get_local_net_id`] for more details.
    fn get_local_net_id(&self) -> impl Future<Output = crate::Result<AmsNetId>> + Send + '_ {
        self.device().get_local_net_id()
    }

    /// Subscribes to AMS router state changes this device is connected to.
    fn subscribe_router(&self) -> impl Future<Output = Receiver<RouterState>> + Send + '_ {
        self.device().subscribe_router()
    }

    /// Reads the current state of this device.
    fn read_state(
        &self,
    ) -> impl Future<Output = crate::Result<(AdsState, DeviceState)>> + Send + '_ {
        self.device().read_state(self.target())
    }

    /// Changes the ADS state (e.g. Run, Stop, Config) of this device.
    fn write_control(
        &self,
        ads_state: AdsState,
        device_state: DeviceState,
    ) -> impl Future<Output = crate::Result<()>> + Send + '_ {
        self.device()
            .write_control(self.target(), ads_state, device_state, &[])
    }

    /// Reads this device's info (version and name).
    fn read_device_info(
        &self,
    ) -> impl Future<Output = crate::Result<(AdsDeviceVersion, String)>> + Send + '_ {
        self.device().read_device_info(self.target())
    }

    /// Subscribes to state changes for this device.
    fn subscribe_state(
        &self,
    ) -> impl Future<Output = crate::Result<(StateReceiver, AdsNotificationHandle)>> + Send + '_
    {
        self.device().subscribe_state(self.target())
    }

    /// Reads `length` bytes from this device at the given index group/offset.
    fn read(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        length: u32,
    ) -> impl Future<Output = crate::Result<Vec<u8>>> + Send + '_ {
        self.device()
            .read(self.target(), index_group, index_offset, length)
    }

    /// Writes `data` to this device at the given index group/offset.
    fn write(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        data: impl Into<Vec<u8>>,
    ) -> impl Future<Output = crate::Result<()>> + Send + '_ {
        self.device()
            .write(self.target(), index_group, index_offset, data.into())
    }

    /// Combined read/write in a single round-trip on this device.
    ///
    /// Writes `write_data` then reads `read_length` bytes back.
    fn read_write(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        read_length: u32,
        write_data: impl Into<Vec<u8>>,
    ) -> impl Future<Output = crate::Result<Vec<u8>>> + Send + '_ {
        self.device().read_write(
            self.target(),
            index_group,
            index_offset,
            read_length,
            write_data.into(),
        )
    }

    /// Adds a device notification on this device.
    fn add_notification(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        notif_attr: AdsNotificationAttrib,
    ) -> impl Future<Output = crate::Result<(NotificationReceiver, AdsNotificationHandle)>> + Send + '_
    {
        self.device()
            .add_notification(self.target(), index_group, index_offset, notif_attr)
    }

    /// Deletes a device notification on this device.
    fn delete_notification(
        &self,
        handle: AdsNotificationHandle,
    ) -> impl Future<Output = crate::Result<()>> + Send + '_ {
        self.device().delete_notification(self.target(), handle)
    }
}

impl fmt::Debug for AdsDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdsDevice")
            .field("source", &self.source())
            .finish()
    }
}

impl PartialEq for AdsDevice {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for AdsDevice {}

impl std::hash::Hash for AdsDevice {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.inner).hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::WindowsFileTime;
    use tcads_core::protocol::{
        AdsAddDeviceNotificationResponse, AdsDeleteDeviceNotificationResponse,
        AdsDeviceNotificationOwned, AdsNotificationSampleOwned, AdsStampHeaderOwned,
    };
    use tcads_core::{AdsHeader, AdsReturnCode, IndexOffset};
    use tcads_io::tokio::AmsStream;

    /// Subscribes to `127.0.0.1.1.1:100` through a fake router that answers from
    /// `device`, the way TwinCAT does, then deletes the subscription.
    ///
    /// Checks that the first sample (sent straight after the response) arrives, and
    /// that the delete closes the receiver.
    async fn loopback_round_trip(client: AmsAddr, device: AmsAddr) {
        let handle = AdsNotificationHandle::from(1u32);

        let (client_io, router_io) = tokio::io::duplex(64 * 1024);
        let (reader, writer) = AmsStream::new(client_io).split();
        let ads = AdsDevice::new(reader, writer, client, Duration::from_secs(2));

        let router = tokio::spawn(async move {
            let (mut rx, mut tx) = AmsStream::new(router_io).split();

            // Add: respond, then send the first sample straight away.
            let request = rx.read_frame().await.unwrap();
            let (header, _) = AdsHeader::parse_prefix(request.payload()).unwrap();
            let response = AdsAddDeviceNotificationResponse::new(
                client,
                device,
                header.invoke_id(),
                AdsReturnCode::Ok,
                handle,
            );
            tx.write_frame(&response.into_frame()).await.unwrap();

            let sample = AdsNotificationSampleOwned::new(handle, vec![0xAB; 4]);
            let stamp = AdsStampHeaderOwned::new(WindowsFileTime::now(), vec![sample]);
            let notification = AdsDeviceNotificationOwned::new(client, device, vec![stamp]);
            tx.write_frame(&notification.into_frame()).await.unwrap();

            // Delete.
            let request = rx.read_frame().await.unwrap();
            let (header, _) = AdsHeader::parse_prefix(request.payload()).unwrap();
            let response = AdsDeleteDeviceNotificationResponse::new(
                client,
                device,
                header.invoke_id(),
                AdsReturnCode::Ok,
            );
            tx.write_frame(&response.into_frame()).await.unwrap();

            // Keep the stream open until the test is done.
            rx.read_frame().await.ok();
        });

        let target = AmsAddr::from_local(100u16);
        let attrib = AdsNotificationAttrib::new(
            4,
            AdsTransMode::ServerOnChange,
            Duration::ZERO,
            Duration::ZERO,
        );
        let (mut samples, handle) = ads
            .add_notification(
                target,
                IndexGroup::SYSTEM_LOGGER,
                IndexOffset::new(0),
                attrib,
            )
            .await
            .unwrap();

        let sample = tokio::time::timeout(Duration::from_secs(2), samples.recv())
            .await
            .expect("first sample was dropped")
            .unwrap();
        assert_eq!(sample.value(), &[0xAB; 4]);

        ads.delete_notification(target, handle).await.unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(2), samples.recv())
            .await
            .expect("delete did not close the receiver");
        assert!(closed.is_none());

        router.abort();
    }

    /// Local router: the client and the device share the router's Net ID.
    #[tokio::test]
    async fn loopback_target_on_local_router() {
        let net_id: AmsNetId = "5.164.43.121.1.1".parse().unwrap();
        loopback_round_trip(AmsAddr::new(net_id, 32800u16), AmsAddr::new(net_id, 100u16)).await;
    }

    /// Remote router (`connect_remote`): the client's route Net ID has nothing in
    /// common with the device's, so it cannot stand in for `127.0.0.1.1.1`.
    #[tokio::test]
    async fn loopback_target_on_remote_router() {
        let client: AmsAddr = "192.168.137.1.1.1:32777".parse().unwrap();
        let device: AmsAddr = "39.139.122.3.1.1:100".parse().unwrap();
        loopback_round_trip(client, device).await;
    }
}
