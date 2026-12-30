use crate::notification::AdsNotification;
use crate::notification::channel::blocking::NotificationReceiver;
use crate::notification::guard::blocking::NotificationGuard;
use crate::tasks::blocking::{
    AdsNotificationDispatcher, AmsRequestDispatchKey, AmsRequestDispatcher, AmsRequestWriter,
    AmsResponseReader, RouterNotificationDispatcher,
};
use std::borrow::Borrow;
use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
#[cfg(unix)]
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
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
use tcads_io::blocking::UnixAmsStream;
use tcads_io::blocking::{AmsReader, AmsWriter, TcpAmsStream};

/// Shared state for an [`AdsDevice`] connection.
///
/// Held behind an [`Arc`] so all [`AdsDevice`] clones share the same connection.
/// Exposed as `pub` for power users who need direct access to the underlying
/// dispatchers to build custom device abstractions on top of the
/// same connection without going through the [`AdsDevice`] API.
///
/// # Lifetime
///
/// The reader and writer threads are tied to the lifetime of this struct.
/// When the last [`AdsDevice`] clone is dropped, `AdsDeviceInner` drops, which
/// shuts the connection down as [`AdsDevice::shutdown`] does.
pub struct AdsDeviceInner {
    pub ams_requests: Arc<AmsRequestDispatcher>,
    pub ads_notifs: Arc<AdsNotificationDispatcher>,
    pub router_notifs: Arc<RouterNotificationDispatcher>,
    pub invoke_id: AtomicU32,
    pub timeout: Option<Duration>,
    source: AmsAddr,
}

impl Drop for AdsDeviceInner {
    fn drop(&mut self) {
        // The reader has a clone of the dispatcher, so without this the writer would never stop.
        // If `shutdown` was called before, the writer is gone or about to go, and ignores this.
        let frame = PortCloseRequest::new(self.source.port()).into_frame();
        let _ = self.ams_requests.send_only(frame);
    }
}

/// A blocking ADS device client.
///
/// `AdsDevice` manages a TCP connection to an AMS router and exposes all
/// standard ADS commands and Sum (batch) operations as synchronous methods.
/// It is designed to be used standalone or as a building block for higher-level
/// device abstractions (like symbol and runtime mapping).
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
/// use tcads_client::devices::blocking::AdsDevice;
/// use std::time::Duration;
///
/// // Connect to the local router at 127.0.0.1:48898 or "/run/ams/tcsyssrv.ams.sock"
/// let device = AdsDevice::connect(Duration::from_secs(5))?;
///
/// // Connect to a router at a specific address using TCP
/// let device = AdsDevice::connect_tcp("192.168.1.50:48898", Duration::from_secs(5))?;
///
/// // On RT Linux or Tc/BSD connect a router at a specified path using a Unix Domain Socket
/// # #[cfg(unix)]
/// let device = AdsDevice::connect_uds("/run/ams/tcsyssrv.ams.sock", Duration::from_secs(5))?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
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
/// use tcads_client::devices::blocking::AdsDevice;
/// use tcads_core::AmsAddr;
///
/// let source: AmsAddr = "192.168.1.10.1.1:32750".parse()?;
/// let device = AdsDevice::connect_remote("192.168.1.120:48898", source, None)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Thread Safety
///
/// `AdsDevice` is [`Clone`], so all clones share the same underlying connection.
/// It is also [`Send`] + [`Sync`], so multiple tasks can issue ADS commands
/// concurrently. Responses are matched to their callers via Invoke ID with no
/// global lock on the connection.
///
/// # Shutdown
///
/// Call [`shutdown`](AdsDevice::shutdown) to disconnect. Dropping the last
/// `AdsDevice` clone does the same. All pending callers receive
/// [`Error::Disconnected`](crate::Error::Disconnected), and notification
/// receivers are closed.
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
    /// use tcads_client::devices::blocking::AdsDevice;
    /// use std::time::Duration;
    ///
    /// let device = AdsDevice::connect(Duration::from_secs(5))?;
    /// println!("Source: {}", device.source());
    /// device.shutdown()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn connect(timeout: impl Into<Option<Duration>>) -> crate::Result<Self> {
        let timeout = timeout.into();

        #[cfg(unix)]
        match Self::connect_uds("/run/ams/tcsyssrv.ams.sock", timeout) {
            Ok(device) => return Ok(device),
            Err(crate::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) => {}
            Err(e) => return Err(e),
        }

        Self::connect_tcp("127.0.0.1:48898", timeout)
    }

    /// Connects to an AMS router at `addr` over TCP.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake to obtain a
    /// dynamically assigned source address.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_client::devices::blocking::AdsDevice;
    ///
    /// let device = AdsDevice::connect_tcp("192.168.1.100:48898", None)?;
    /// println!("Source: {}", device.source());
    /// device.shutdown()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn connect_tcp(
        addr: impl ToSocketAddrs,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let (reader, writer) = match timeout {
            Some(duration) => {
                let addr: SocketAddr = addr.to_socket_addrs()?.next().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "could not resolve address",
                    )
                })?;
                TcpAmsStream::connect_timeout(&addr, duration)?.try_split()?
            }
            None => TcpAmsStream::connect(addr)?.try_split()?,
        };
        Self::new(reader, writer, AmsAddr::default(), timeout).register()
    }

    /// Connects to a local AMS router over a Unix Domain Socket.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake to obtain a
    /// dynamically assigned source address.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_client::devices::blocking::AdsDevice;
    ///
    /// let device = AdsDevice::connect_uds("/run/ams/tcsyssrv.ams.sock", None)?;
    /// println!("Source: {}", device.source());
    /// device.shutdown()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Timeout
    ///
    /// [`std::os::unix::net::UnixStream::connect`] has no timeout parameter, so
    /// the `timeout` here applies only to ADS command round-trips *after* the
    /// socket is established, not to the connect itself. Use the Tokio variant if you
    /// need a bounded connect.
    #[cfg(unix)]
    pub fn connect_uds(
        path: impl AsRef<Path>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let stream = UnixAmsStream::connect(path)?;
        let (reader, writer) = stream.try_split()?;
        Self::new(reader, writer, AmsAddr::default(), timeout).register()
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
    /// use tcads_client::devices::blocking::AdsDevice;
    /// use tcads_core::AmsAddr;
    ///
    /// // Source Net ID must match the static route entry on the remote router
    /// // The port can be any unused number.
    /// let source: AmsAddr = "192.168.1.10.1.1:32750".parse()?;
    /// let device = AdsDevice::connect_remote("192.168.1.120:48898", source, None)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn connect_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let (reader, writer) = match timeout {
            Some(duration) => {
                let addr: SocketAddr = addr.to_socket_addrs()?.next().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "could not resolve address",
                    )
                })?;
                TcpAmsStream::connect_timeout(&addr, duration)?.try_split()?
            }
            None => TcpAmsStream::connect(addr)?.try_split()?,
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
    /// use tcads_io::blocking::{AmsReader, AmsWriter};
    /// use tcads_client::devices::blocking::AdsDevice;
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
        R: Read + Send + 'static,
        W: Write + Send + 'static,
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
            }),
        }
    }

    /// Performs the `PortConnect` handshake of a new device, and stores the address it is given.
    fn register(mut self) -> crate::Result<Self> {
        let source = self.port_connect()?;
        Arc::get_mut(&mut self.inner)
            .expect("a new device has no clones")
            .source = source;
        Ok(self)
    }

    /// Gracefully shuts down the connection.
    ///
    /// Sends a [`PortClose`](PortCloseRequest) frame to the router. The writer
    /// thread writes it and exits, dropping the channel receiver which invalidates
    /// all senders. The router closes the TCP connection, causing the reader thread
    /// to hit EOF and exit, clearing all pending callers and notification subscribers.
    ///
    /// If the send fails (already disconnected) this returns `Ok(())` meaning the
    /// connection is already gone.
    pub fn shutdown(&self) -> crate::Result<()> {
        let frame = PortCloseRequest::new(self.source().port()).into_frame();
        let _ = self.inner.ams_requests.send_only(frame);
        Ok(())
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
    /// connection, causing subsequent calls to return.
    /// [`Error::Disconnected`](crate::Error::Disconnected).
    pub fn get_local_net_id(&self) -> crate::Result<AmsNetId> {
        let frame = GetLocalNetIdRequest::into_frame();
        let rx = self
            .inner
            .ams_requests
            .dispatch(AmsRequestDispatchKey::GetLocalNetId, frame)?;
        let resp = GetLocalNetIdResponse::try_from(self.wait(rx)?)?;

        Ok(resp.net_id())
    }

    /// Subscribes to router state changes.
    ///
    /// Returns a [`Receiver`] that yields each [`RouterState`] transition.
    /// The receiver yields [`Err`] when the connection is lost or all
    /// `AdsDevice` clones are dropped.
    pub fn subscribe_router(&self) -> crate::Result<Receiver<RouterState>> {
        self.inner.router_notifs.subscribe()
    }

    /// Reads the device version and name from `target`.
    pub fn read_device_info(&self, target: AmsAddr) -> crate::Result<(AdsDeviceVersion, String)> {
        let invoke_id = self.next_invoke_id();

        let frame = AdsReadDeviceInfoRequest::new(target, self.source(), invoke_id).into_frame();

        let frame = self.send_and_wait(frame, invoke_id)?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsReadDeviceInfo, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, version, device_name) = AdsReadDeviceInfoResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok((version, device_name.as_str().into()))
    }

    /// Reads the ADS and device state of `target`.
    pub fn read_state(&self, target: AmsAddr) -> crate::Result<(AdsState, DeviceState)> {
        let invoke_id = self.next_invoke_id();

        let frame = AdsReadStateRequest::new(target, self.source(), invoke_id).into_frame();

        let frame = self.send_and_wait(frame, invoke_id)?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsReadState, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, ads_state, device_state) = AdsReadStateResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok((ads_state, device_state))
    }

    /// Changes the ADS and device state of `target`.
    ///
    /// If this returns [`Error::Timeout`](crate::Error::Timeout), the target may still have done it.
    pub fn write_control(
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

        let frame = self.send_and_wait(frame, invoke_id)?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsWriteControl, false)?;
        Self::check_result(header.error_code())?;

        let err_code = AdsWriteControlResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok(())
    }

    /// Reads `length` of bytes from `target` at specified a `index_group` and `index_offset`.
    pub fn read(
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

        let frame = self.send_and_wait(frame, invoke_id)?;

        let (header, payload) = parse_ads_frame(&frame, AdsCommand::AdsRead, false)?;
        Self::check_result(header.error_code())?;

        let (err_code, data) = AdsReadResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        Ok(data.into())
    }

    /// Writes `data` to `target` at a specified `index_group` and `index_offset`.
    ///
    /// If this returns [`Error::Timeout`](crate::Error::Timeout), the target may still have done it.
    pub fn write(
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

        let frame = self.send_and_wait(frame, invoke_id)?;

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
    pub fn read_write(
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

        let frame = self.send_and_wait(frame, invoke_id)?;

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
    /// The receiver yields [`Err`] after [`delete_notification`](Self::delete_notification)
    /// is called, or when the router transitions to [`RouterState::Stop`] or [`RouterState::Removed`].
    ///
    /// A sample without data means that the device ended the subscription, for example because
    /// its handle became invalid. The receiver yields that sample, and then [`Err`].
    ///
    /// The receiver holds up to 10,000 unread samples. If you read more slowly than they arrive, the
    /// oldest ones are dropped, see [`NotificationReceiver`].
    ///
    /// # Note
    ///
    /// The target device may fire an initial sample upon registration.
    pub fn add_notification(
        &self,
        target: AmsAddr,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        notif_attr: AdsNotificationAttrib,
    ) -> crate::Result<(NotificationReceiver, AdsNotificationHandle)> {
        let invoke_id = self.next_invoke_id();

        let rx = self.inner.ads_notifs.pre_register(invoke_id)?;

        let frame = AdsAddDeviceNotificationRequest::new(
            target,
            self.source(),
            invoke_id,
            index_group,
            index_offset,
            notif_attr,
        )
        .into_frame();

        let frame = self.send_and_wait(frame, invoke_id)?;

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
            .record_route(target, *header.source())?;
        self.inner.ads_notifs.claim(*header.source(), [handle])?;

        Ok((rx, handle))
    }

    /// Deletes a device notification on `target`.
    ///
    /// The receiver obtained from [`add_notification`](Self::add_notification)
    /// will yield [`Err`] on its next [`recv`](NotificationReceiver::recv) call.
    pub fn delete_notification(
        &self,
        target: AmsAddr,
        handle: AdsNotificationHandle,
    ) -> crate::Result<()> {
        let invoke_id = self.next_invoke_id();

        let frame =
            AdsDeleteDeviceNotificationRequest::new(target, self.source(), invoke_id, handle)
                .into_frame();

        let frame = self.send_and_wait(frame, invoke_id)?;

        let (header, payload) =
            parse_ads_frame(&frame, AdsCommand::AdsDeleteDeviceNotification, false)?;
        Self::check_result(header.error_code())?;

        let err_code = AdsDeleteDeviceNotificationResponse::parse_payload(payload)?;
        Self::check_result(err_code)?;

        self.inner.ads_notifs.remove(target, handle)?;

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
    /// corruption, or unexpected state transitions that affect the entire PLC task.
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
    pub unsafe fn write_frame(&self, frame: AmsFrame) -> crate::Result<Receiver<AmsFrame>> {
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
        self.inner.ams_requests.dispatch(key, frame)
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
    /// who need to build custom device abstractions that require manual `InvokeId`
    /// management for custom protocol frames.
    pub fn next_invoke_id(&self) -> InvokeId {
        self.inner.invoke_id.fetch_add(1, Ordering::Relaxed)
    }

    fn port_connect(&self) -> crate::Result<AmsAddr> {
        let frame = PortConnectRequest::default().into_frame();
        let rx = self
            .inner
            .ams_requests
            .dispatch(AmsRequestDispatchKey::PortConnect, frame)?;
        let resp = PortConnectResponse::try_from(self.wait(rx)?)?;

        Ok(*resp.addr())
    }

    fn send_and_wait(&self, frame: AmsFrame, invoke_id: InvokeId) -> crate::Result<AmsFrame> {
        let call = self.inner.ams_requests.call(invoke_id, frame)?;
        call.answer(self.inner.timeout)
    }

    fn wait(&self, rx: Receiver<AmsFrame>) -> crate::Result<AmsFrame> {
        match self.inner.timeout {
            Some(duration) => Ok(rx.recv_timeout(duration)?),
            None => Ok(rx.recv()?),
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
    pub fn read_multi<I, R>(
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
        let mut buf = Vec::with_capacity(requests.len() * SumReadRequest::LENGTH);

        for req in requests {
            let req = req.borrow();
            req.write_to(&mut buf);
            expected_data_len += u64::from(req.length());
        }

        let read_len = super::sum_read_len(n as usize, expected_data_len)?;
        let resp = self.read_write(
            target,
            IndexGroup::SUM_READ_EX,
            IndexOffset::new(n),
            read_len,
            buf,
        )?;

        Ok(SumReadResponseOwned::new(resp, n as usize))
    }

    /// Sends multiple Write ADS requests to the PLC in a single network transaction.
    ///
    /// Iterating over the returned [`SumWriteResponse`] yields a `Result<(), AdsReturnCode>`
    /// for each variable, indicating whether the PLC successfully accepted the write payload.
    pub fn write_multi<'a, I>(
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
        let resp = self.read_write(
            target,
            IndexGroup::SUM_WRITE,
            IndexOffset::new(n as u32),
            read_len,
            buf,
        )?;

        Ok(SumWriteResponse::new(resp).map_err(AdsError::from)?)
    }

    /// Sends an ADS read-write batch request to the PLC in a single network transaction.
    ///
    /// This is most commonly used to dynamically resolve multiple symbol names into
    /// handle integers using Index Group `0xF003` in a single round-trip.
    pub fn read_write_multi<'a, I>(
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
        let resp = self.read_write(
            target,
            IndexGroup::SUM_READ_WRITE,
            IndexOffset::new(n as u32),
            read_len,
            buf,
        )?;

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
    /// * **Success:** Yields the assigned [`AdsNotificationHandle`] and a dedicated [`NotificationReceiver`] of [`AdsNotification`]s for that variable.
    /// * **Failure:** Yields an `AdsReturnCode`. The internal channel is automatically dropped, preventing memory leaks.
    ///
    /// The receivers behave as those of [`add_notification`](Self::add_notification).
    #[allow(clippy::type_complexity)]
    pub fn add_multi_notifications<I, R>(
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
        let receivers = self.inner.ads_notifs.pre_register_batch(invoke_id, n)?;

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

        let rx = self
            .inner
            .ams_requests
            .dispatch(AmsRequestDispatchKey::AdsCommand(invoke_id), frame)?;

        let response_frame = match self.inner.timeout {
            Some(duration) => rx.recv_timeout(duration)?,
            None => rx.recv()?,
        };

        let (header, payload) = parse_ads_frame(&response_frame, AdsCommand::AdsReadWrite, false)?;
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
            .record_route(target, *header.source())?;
        self.inner
            .ads_notifs
            .claim(*header.source(), parsed_results.iter().flatten().copied())?;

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
    pub fn delete_multi_notifications<I, R>(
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

        let resp_bytes = self.read_write(
            target,
            IndexGroup::SUM_DELETE_NOTIFICATION,
            IndexOffset::new(n as u32),
            (n * 4) as u32,
            buf,
        )?;

        let resp = SumDeleteNotificationResponse::new(resp_bytes)
            .map_err(|e| crate::Error::from(AdsError::from(e)))?;

        for (handle, result) in handles.into_iter().zip(resp.iter()) {
            if result.is_ok() {
                let _ = self.inner.ads_notifs.remove(target, *handle.borrow());
            }
        }

        Ok(resp)
    }

    /// Subscribes to ADS State and Device State change notifications.
    ///
    /// This notification fires whenever the target PLC transitions between
    /// execution states (e.g. from `RUN` to `STOP` or `CONFIG`).
    pub fn subscribe_state(
        &self,
        target: AmsAddr,
    ) -> crate::Result<(StateReceiver, AdsNotificationHandle)> {
        let (rx, notif_handle) = self.add_notification(
            target,
            IndexGroup::DEVICE_DATA,
            IndexOffset::ZERO,
            AdsNotificationAttrib::new(
                4,
                AdsTransMode::ServerOnChange,
                Duration::ZERO,
                Duration::ZERO,
            ),
        )?;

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

    /// Blocks until the state changes.
    ///
    /// Returns [`Err(Error::Disconnected)`](crate::Error::Disconnected) when the subscription
    /// ends or the connection is lost.
    pub fn recv(&self) -> crate::Result<AdsNotification<(AdsState, DeviceState)>> {
        Self::decode(self.rx.recv()?)
    }

    /// Blocks until the state changes or `timeout` elapses.
    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> crate::Result<AdsNotification<(AdsState, DeviceState)>> {
        Self::decode(self.rx.recv_timeout(timeout)?)
    }

    /// Returns the new state if a change is immediately available, without blocking.
    pub fn try_recv(&self) -> crate::Result<Option<AdsNotification<(AdsState, DeviceState)>>> {
        match self.rx.try_recv() {
            Ok(notification) => Ok(Some(Self::decode(notification)?)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(crate::Error::Disconnected),
        }
    }

    /// Returns an iterator that blocks on each call, yielding new states.
    pub fn iter(
        &self,
    ) -> impl Iterator<Item = crate::Result<AdsNotification<(AdsState, DeviceState)>>> + '_ {
        std::iter::from_fn(move || match self.recv() {
            Err(crate::Error::Disconnected) => None,
            result => Some(result),
        })
    }

    /// Explicitly cancels the subscription.
    pub fn unsubscribe(self) -> crate::Result<()> {
        self.guard.cancel()
    }
}

/// A universal trait for high-level devices that represent a specific TwinCAT subsystem.
pub trait AdsDeviceExt {
    /// Returns a reference to the underlying transport device.
    fn device(&self) -> &AdsDevice;

    /// Returns the target address for this device.
    fn target(&self) -> AmsAddr;

    /// Returns the local AMS net id of the of this device.
    ///
    /// See [`AdsDevice::get_local_net_id`] for more details.
    fn get_local_net_id(&self) -> crate::Result<AmsNetId> {
        self.device().get_local_net_id()
    }

    /// Subscribes to AMS router state changes this device is connected to.
    fn subscribe_router(&self) -> crate::Result<Receiver<RouterState>> {
        self.device().subscribe_router()
    }

    /// Reads the current state of this device.
    fn read_state(&self) -> crate::Result<(AdsState, DeviceState)> {
        self.device().read_state(self.target())
    }

    /// Changes the ADS state (e.g. Run, Stop, Config) of this device.
    fn write_control(&self, ads_state: AdsState, device_state: DeviceState) -> crate::Result<()> {
        self.device()
            .write_control(self.target(), ads_state, device_state, [])
    }

    /// Reads this device's info (version and name).
    fn read_device_info(&self) -> crate::Result<(AdsDeviceVersion, String)> {
        self.device().read_device_info(self.target())
    }

    /// Subscribes to state changes for this device.
    fn subscribe_state(&self) -> crate::Result<(StateReceiver, AdsNotificationHandle)> {
        self.device().subscribe_state(self.target())
    }

    /// Reads `length` bytes from this device at the given index group/offset.
    fn read(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        length: u32,
    ) -> crate::Result<Vec<u8>> {
        self.device()
            .read(self.target(), index_group, index_offset, length)
    }

    /// Writes `data` to this device at the given index group/offset.
    fn write(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        data: impl Into<Vec<u8>>,
    ) -> crate::Result<()> {
        self.device()
            .write(self.target(), index_group, index_offset, data)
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
    ) -> crate::Result<Vec<u8>> {
        self.device().read_write(
            self.target(),
            index_group,
            index_offset,
            read_length,
            write_data,
        )
    }

    /// Adds a device notification on this device.
    fn add_notification(
        &self,
        index_group: IndexGroup,
        index_offset: IndexOffset,
        notif_attr: AdsNotificationAttrib,
    ) -> crate::Result<(NotificationReceiver, AdsNotificationHandle)> {
        self.device()
            .add_notification(self.target(), index_group, index_offset, notif_attr)
    }

    /// Deletes a device notification on this device.
    fn delete_notification(&self, handle: AdsNotificationHandle) -> crate::Result<()> {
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
