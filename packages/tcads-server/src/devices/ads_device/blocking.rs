use crate::tasks::blocking::{AdsRequest, AmsRequestReader, AmsResponseWriter, Registry};
use std::fmt;
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
#[cfg(unix)]
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tcads_core::protocol::{PortConnectRequest, PortConnectResponse};
use tcads_core::{AmsAddr, AmsPort};
#[cfg(unix)]
use tcads_io::blocking::UnixAmsStream;
use tcads_io::blocking::{AmsReader, AmsWriter, TcpAmsStream};

/// A blocking ADS server device.
///
/// [`AdsDevice`] registers a port on an AMS router and receives the ADS requests that clients
/// send to that port. Each request arrives as an [`AdsRequest`] that carries the parsed request
/// and the [`Responder`](crate::tasks::blocking::responder::Responder) that answers it.
///
/// # Connection
///
/// There are two ways to connect depending on whether an AMS router is running on the server
/// machine.
///
/// ### 1. Registering a port on a local router
///
/// Use [`bind`](Self::bind) to auto-select the fastest available transport, or
/// [`bind_tcp`](Self::bind_tcp) / [`bind_uds`](Self::bind_uds) to require a specific one. All
/// three perform a [`PortConnect`](PortConnectRequest) handshake for the port you ask for.
///
/// ```no_run
/// use tcads_server::devices::blocking::AdsDevice;
/// use std::time::Duration;
///
/// // Register port 26777 on the local router at 127.0.0.1:48898 or "/run/ams/tcsyssrv.ams.sock"
/// let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
///
/// // Register on a router at a specific address using TCP
/// let server = AdsDevice::bind_tcp("192.168.1.50:48898", 26777, Duration::from_secs(5))?;
///
/// // On RT Linux or Tc/BSD, register on a router at a specific path using a Unix Domain Socket
/// # #[cfg(unix)]
/// let server = AdsDevice::bind_uds("/run/ams/tcsyssrv.ams.sock", 26777, Duration::from_secs(5))?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// ### 2. Connecting directly to a remote router
///
/// Use [`bind_remote`](Self::bind_remote) when no local router is present. The source address
/// must be pre-configured as a static route on the remote router, see
/// [`bind_remote`](Self::bind_remote) for details.
///
/// ```no_run
/// use tcads_server::devices::blocking::AdsDevice;
/// use tcads_core::AmsAddr;
///
/// let source: AmsAddr = "192.168.1.10.1.1:26777".parse()?;
/// let server = AdsDevice::bind_remote("192.168.1.120:48898", source, None)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Handling Requests
///
/// Loop over [`incoming`](Self::incoming), or call [`recv`](Self::recv),
/// [`recv_timeout`](Self::recv_timeout) or [`try_recv`](Self::try_recv). Answer each request
/// through its responder. A responder that is dropped without an answer replies
/// `AdsErrDeviceAborted`, so the client is never left waiting for its timeout.
///
/// ```no_run
/// use tcads_core::{AdsReturnCode, AdsState};
/// use tcads_server::devices::blocking::AdsDevice;
/// use tcads_server::tasks::blocking::AdsRequest;
///
/// let server = AdsDevice::bind(26777, None)?;
/// let mut state = (AdsState::Run, 0);
///
/// for request in server.incoming() {
///     match request {
///         AdsRequest::ReadState(resp) => resp.ok(state.0, state.1)?,
///         AdsRequest::WriteControl { ads_state, device_state, responder: resp, .. } => match ads_state {
///             AdsState::Run | AdsState::Stop => {
///                 state = (ads_state, device_state);
///                 resp.ok()?
///             }
///             _ => resp.err(AdsReturnCode::AdsErrDeviceInvalidState)?,
///         },
///         _ => {}
///     }
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Notifications
///
/// Answering [`AdsRequest::AddNotification`] with `ok` returns a
/// [`Notifier`](crate::tasks::blocking::Notifier), which sends samples to that client until either
/// side ends the subscription. See [`Notifier`](crate::tasks::blocking::Notifier) for an example.
///
/// # Threads
///
/// `AdsDevice` starts a reader thread and a writer thread. The reader parses incoming frames
/// into requests and answers malformed or unsupported requests itself. The writer sends every
/// response in the order it was given. `AdsDevice` is not [`Clone`]: it has a single owner, and
/// dropping it is the end of the server.
///
/// # Shutdown
///
/// Call [`shutdown`](Self::shutdown), or [`ShutdownToken::shutdown`] from another thread, to
/// send a `PortClose` to the router. [`incoming`](Self::incoming) ends once the router closes
/// the connection, and [`join`](Self::join) waits for both threads and returns why the
/// connection ended.
///
/// Requests without an answer at that point are answered `AdsErrDeviceAborted`, whether they are
/// still waiting to be received or their responder is held somewhere. The ones still waiting are
/// never handed to you, so a write whose client was told it failed is not applied. Answering one
/// you already hold returns [`Error::Disconnected`](crate::Error::Disconnected). The same happens
/// when the connection is lost. Every subscriber gets a last sample without data, which tells it
/// that the subscription ended.
///
/// Dropping the device shuts it down as well, so an early return from your server does not leave
/// the port registered. It does not wait for the last frames to be sent. If the program is about
/// to exit, call [`shutdown`](Self::shutdown) and [`join`](Self::join) instead, or clients may
/// not get them.
pub struct AdsDevice {
    source: AmsAddr,
    request_rx: Receiver<AdsRequest>,
    token: ShutdownOnDrop,
    reader: JoinHandle<crate::Result<()>>,
    writer: JoinHandle<()>,
}

impl AdsDevice {
    /// Registers `port` on the local AMS router at `127.0.0.1:48898`, or at
    /// `/run/ams/tcsyssrv.ams.sock` on Unix systems (Beckhoff RT Linux or Tc/BSD).
    ///
    /// On Unix, the Unix Domain Socket is tried first. If it does not exist or refuses the
    /// connection, TCP is used instead.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake for `port`. The `timeout`
    /// bounds the connect (on TCP) and the wait for the router's answer.
    ///
    /// # Errors
    ///
    /// - [`Error::PortConnectClosed`](crate::Error::PortConnectClosed) if the router closes the
    ///   connection instead of answering, usually because the port is already in use.
    /// - [`Error::PortConnectTimeout`](crate::Error::PortConnectTimeout) if the router does not
    ///   answer within `timeout`.
    /// - [`Error::PortMismatch`](crate::Error::PortMismatch) if the router assigns a different
    ///   port than the one asked for.
    ///
    /// # Note
    ///
    /// On Windows, connecting via `127.0.0.1` requires the `EnableAmsTcpLoopback` registry key
    /// to be set. This is enabled by default in TwinCAT 4024.5 and newer.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::blocking::AdsDevice;
    /// use std::time::Duration;
    ///
    /// let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    /// println!("Listening on {}", server.source());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn bind(
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let port = port.into();
        let timeout = timeout.into();

        #[cfg(unix)]
        match Self::bind_uds("/run/ams/tcsyssrv.ams.sock", port, timeout) {
            Ok(device) => return Ok(device),
            Err(crate::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) => {}
            Err(e) => return Err(e),
        }

        Self::bind_tcp("127.0.0.1:48898", port, timeout)
    }

    /// Registers `port` on an AMS router at `addr` over TCP.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake for `port`. The `timeout`
    /// bounds the connect and the wait for the router's answer. See [`bind`](Self::bind) for
    /// the errors the handshake can return.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::blocking::AdsDevice;
    ///
    /// let server = AdsDevice::bind_tcp("127.0.0.1:48898", 26777, None)?;
    /// println!("Listening on {}", server.source());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn bind_tcp(
        addr: impl ToSocketAddrs,
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let timeout = timeout.into();
        let (mut reader, mut writer) = Self::connect_tcp(addr, timeout)?.try_split()?;

        reader.get_ref().set_read_timeout(timeout)?;
        let addr = Self::handshake(&mut reader, &mut writer, port)?;
        reader.get_ref().set_read_timeout(None)?;

        Ok(Self::new(reader, writer, addr))
    }

    /// Registers `port` on a local AMS router over a Unix Domain Socket.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake for `port`. See
    /// [`bind`](Self::bind) for the errors the handshake can return.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::blocking::AdsDevice;
    ///
    /// let server = AdsDevice::bind_uds("/run/ams/tcsyssrv.ams.sock", 26777, None)?;
    /// println!("Listening on {}", server.source());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Timeout
    ///
    /// [`std::os::unix::net::UnixStream::connect`] has no timeout parameter, so the `timeout`
    /// here applies only to the wait for the router's answer, not to the connect itself.
    #[cfg(unix)]
    pub fn bind_uds(
        path: impl AsRef<Path>,
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let stream = UnixAmsStream::connect(path)?;
        let (mut reader, mut writer) = stream.try_split()?;

        reader.get_ref().set_read_timeout(timeout.into())?;
        let addr = Self::handshake(&mut reader, &mut writer, port)?;
        reader.get_ref().set_read_timeout(None)?;

        Ok(Self::new(reader, writer, addr))
    }

    /// Connects directly to a remote AMS router without a local router.
    ///
    /// Use this when no AMS router is running on the server machine.
    ///
    /// The `source` address must be pre-configured as a static route on the remote router. The
    /// remote router identifies the server by the source address carried in each AMS frame,
    /// and routes requests for `source` to this connection.
    ///
    /// # Note
    ///
    /// Frames from unrecognized source addresses will cause the router to close the TCP
    /// connection.
    ///
    /// The [`PortConnect`](PortConnectRequest) handshake is **not** performed. Remote routers do
    /// not support this command and will also close the TCP connection if they receive one.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSource`](crate::Error::InvalidSource) if the port of `source` is `0`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::blocking::AdsDevice;
    /// use tcads_core::AmsAddr;
    ///
    /// // Source Net ID must match the static route entry on the remote router.
    /// // The port is the one clients will address this server on.
    /// let source: AmsAddr = "192.168.1.10.1.1:26777".parse()?;
    /// let server = AdsDevice::bind_remote("192.168.1.120:48898", source, None)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn bind_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let source = source.into();
        if source.port() == AmsPort::new(0) {
            return Err(crate::Error::InvalidSource(source));
        }

        let (reader, writer) = Self::connect_tcp(addr, timeout.into())?.try_split()?;
        Ok(Self::new(reader, writer, source))
    }

    /// Creates an [`AdsDevice`] from an already-split reader and writer.
    ///
    /// This is the low-level constructor intended for power users who need full control over
    /// the underlying transport to, for example, use a TLS stream or inject mock streams in
    /// tests.
    ///
    /// Unlike the `bind_*` constructors, `new` does **not** perform a `PortConnect` handshake.
    /// The caller is responsible for registering the port and providing the `source` address
    /// that clients will send requests to.
    ///
    /// # Example
    ///
    /// ```no_run ignore
    /// use tcads_io::blocking::{AmsReader, AmsWriter};
    /// use tcads_server::devices::blocking::AdsDevice;
    ///
    /// let reader = AmsReader::new(/* your reader */);
    /// let writer = AmsWriter::new(/* your writer */);
    /// let source = "192.168.1.10.1.1:26777".parse()?;
    /// let server = AdsDevice::new(reader, writer, source);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new<R, W>(reader: AmsReader<R>, writer: AmsWriter<W>, source: impl Into<AmsAddr>) -> Self
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
    {
        let source = source.into();

        let (write_tx, writer) = AmsResponseWriter::spawn(writer);
        let registry = Registry::new(write_tx);
        let token = ShutdownToken {
            registry: registry.clone(),
            port: source.port(),
        };
        let (request_rx, reader) = AmsRequestReader::spawn(registry, reader);

        Self {
            request_rx,
            source,
            token: ShutdownOnDrop(token),
            reader,
            writer,
        }
    }

    /// Sends a `PortClose` to the router to end the connection.
    ///
    /// The `PortClose` is queued behind any responses already given, so those still go out
    /// first. Requests without an answer are answered `AdsErrDeviceAborted`.
    /// [`incoming`](Self::incoming) ends once the router closes the connection. Calling this
    /// more than once, or after the connection has ended, does nothing.
    ///
    /// To shut down from another thread, use a [`ShutdownToken`] from
    /// [`shutdown_token`](Self::shutdown_token).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::blocking::AdsDevice;
    ///
    /// let server = AdsDevice::bind(26777, None)?;
    /// server.shutdown();
    /// server.join()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn shutdown(&self) {
        self.token.0.shutdown();
    }

    /// Returns a token that can shut this device down from anywhere, such as another
    /// thread or a Ctrl-C handler.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::thread;
    /// use std::time::Duration;
    /// use tcads_server::devices::blocking::AdsDevice;
    ///
    /// let server = AdsDevice::bind(26777, None)?;
    /// let token = server.shutdown_token();
    ///
    /// thread::spawn(move || {
    ///     thread::sleep(Duration::from_secs(60));
    ///     token.shutdown();
    /// });
    ///
    /// for request in server.incoming() {
    ///     // ...
    /// #   drop(request);
    /// }
    /// server.join()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn shutdown_token(&self) -> ShutdownToken {
        self.token.0.clone()
    }

    /// Waits for the connection to end and returns why it ended.
    ///
    /// Blocks until the connection closes, so call [`shutdown`](Self::shutdown) first unless
    /// the other side is expected to close it. When `join` returns, both threads have exited,
    /// so it is safe to [`bind`](Self::bind) the same port again.
    ///
    /// # Errors
    ///
    /// The error the reader thread stopped with, such as an I/O error on the connection.
    /// A connection the router closed normally returns `Ok(())`.
    ///
    /// # Panics
    ///
    /// If the reader or writer thread panicked, the panic is resumed here.
    pub fn join(self) -> crate::Result<()> {
        // The other fields, and with them the shutdown on drop, live until this returns.
        let Self { reader, writer, .. } = self;

        let result = reader
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e));

        // The reader closed the registry on its way out, so the writer stops as well.
        writer
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e));
        result
    }

    /// Returns the address of this server: the address clients send requests to.
    pub fn source(&self) -> AmsAddr {
        self.source
    }

    /// Blocks until the next request arrives.
    ///
    /// Requests aborted by a shutdown or a lost connection are skipped.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) once the connection has ended.
    pub fn recv(&self) -> crate::Result<AdsRequest> {
        loop {
            let request = self.request_rx.recv()?;
            if request.is_live() {
                return Ok(request);
            }
        }
    }

    /// Waits up to `timeout` for the next request.
    ///
    /// Requests aborted by a shutdown or a lost connection are skipped, without restarting the
    /// timeout.
    ///
    /// # Errors
    ///
    /// - [`Error::Timeout`](crate::Error::Timeout) if no request arrived in time.
    /// - [`Error::Disconnected`](crate::Error::Disconnected) once the connection has ended.
    pub fn recv_timeout(&self, timeout: Duration) -> crate::Result<AdsRequest> {
        let start = Instant::now();
        loop {
            let remaining = timeout.saturating_sub(start.elapsed());
            let request = self.request_rx.recv_timeout(remaining)?;
            if request.is_live() {
                return Ok(request);
            }
        }
    }

    /// Returns the next request if one is waiting, or `None` if there is none yet.
    ///
    /// Requests aborted by a shutdown or a lost connection are skipped.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) once the connection has ended.
    pub fn try_recv(&self) -> crate::Result<Option<AdsRequest>> {
        loop {
            match self.request_rx.try_recv() {
                Ok(request) if request.is_live() => return Ok(Some(request)),
                Ok(_) => {}
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err(crate::Error::Disconnected),
            }
        }
    }

    /// Returns an iterator over incoming requests.
    ///
    /// The iterator blocks while waiting for the next request and ends when the connection
    /// closes, so a `for` loop over it is the whole life of the server. Like
    /// [`recv`](Self::recv), it skips requests aborted by a shutdown or a lost connection.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_core::AdsDeviceVersion;
    /// use tcads_server::devices::blocking::AdsDevice;
    /// use tcads_server::tasks::blocking::AdsRequest;
    ///
    /// let server = AdsDevice::bind(26777, None)?;
    ///
    /// for request in server.incoming() {
    ///     if let AdsRequest::ReadDeviceInfo(resp) = request {
    ///         resp.ok(AdsDeviceVersion::new(0, 2, 2), "Rust Server")?;
    ///     }
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn incoming(&self) -> Incoming<'_> {
        Incoming { device: self }
    }

    /// Asks the AMS router for `port` and returns the address it assigns.
    fn handshake<R: Read, W: Write>(
        reader: &mut AmsReader<R>,
        writer: &mut AmsWriter<W>,
        port: impl Into<AmsPort>,
    ) -> crate::Result<AmsAddr> {
        let port = port.into();
        writer.write_frame(&PortConnectRequest::new(port).into_frame())?;

        let frame = match reader.read_frame() {
            Ok(frame) => frame,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Err(crate::Error::PortConnectClosed { port });
            }
            // Unix reports a read timeout as WouldBlock, Windows as TimedOut
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err(crate::Error::PortConnectTimeout { port });
            }
            Err(e) => return Err(e.into()),
        };

        let addr = *PortConnectResponse::try_from(&frame)?.addr();
        if port != AmsPort::from(0) && addr.port() != port {
            return Err(crate::Error::PortMismatch {
                requested: port,
                assigned: addr,
            });
        }
        Ok(addr)
    }

    /// Connects over TCP. With a timeout, tries every resolved address in turn, the
    /// same as [`std::net::TcpStream::connect`] does without one.
    fn connect_tcp(
        addr: impl ToSocketAddrs,
        timeout: Option<Duration>,
    ) -> crate::Result<TcpAmsStream> {
        let Some(timeout) = timeout else {
            return Ok(TcpAmsStream::connect(addr)?);
        };

        let mut last_err = None;
        for addr in addr.to_socket_addrs()? {
            match TcpAmsStream::connect_timeout(&addr, timeout) {
                Ok(stream) => return Ok(stream),
                Err(e) => last_err = Some(e),
            }
        }
        Err(crate::Error::from(last_err.unwrap_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "could not resolve address",
            )
        })))
    }
}

impl fmt::Debug for AdsDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdsDevice")
            .field("source", &self.source)
            .finish()
    }
}

/// Shuts an [`AdsDevice`] down from anywhere. Cheap to clone.
///
/// Get one from [`AdsDevice::shutdown_token`]. Calling [`shutdown`](Self::shutdown) more than
/// once, or after the connection has already ended, does nothing.
///
/// Keeping a token alive, for example in a Ctrl-C handler, does not keep the connection or its
/// threads alive.
///
/// # Example
///
/// ```no_run
/// use std::thread;
/// use tcads_server::devices::blocking::AdsDevice;
///
/// let server = AdsDevice::bind(26777, None)?;
///
/// // Stop the server when Enter is pressed.
/// let token = server.shutdown_token();
/// thread::spawn(move || {
///     let _ = std::io::stdin().read_line(&mut String::new());
///     token.shutdown();
/// });
///
/// for request in server.incoming() {
///     // ...
/// #   drop(request);
/// }
/// server.join()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct ShutdownToken {
    registry: Registry,
    port: AmsPort,
}

impl ShutdownToken {
    /// Sends a `PortClose` to the router. It is queued behind any responses already given, so
    /// those still go out first. See [`AdsDevice::shutdown`].
    pub fn shutdown(&self) {
        self.registry.shutdown(self.port);
    }
}

impl fmt::Debug for ShutdownToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShutdownToken")
            .field("port", &self.port)
            .finish()
    }
}

/// Shuts the device down when it is dropped.
///
/// A field instead of `impl Drop for AdsDevice`, because [`AdsDevice::join`] moves the thread
/// handles out, which a type with its own `Drop` does not allow.
struct ShutdownOnDrop(ShutdownToken);

impl Drop for ShutdownOnDrop {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// An iterator over the requests an [`AdsDevice`] receives.
///
/// Returned by [`AdsDevice::incoming`]. Each call to `next` blocks until a request arrives, and
/// the iterator ends when the connection closes.
pub struct Incoming<'a> {
    device: &'a AdsDevice,
}

impl Iterator for Incoming<'_> {
    type Item = AdsRequest;

    fn next(&mut self) -> Option<AdsRequest> {
        self.device.recv().ok()
    }
}
