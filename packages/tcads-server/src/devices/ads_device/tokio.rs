use super::shutdown::{ShutdownOnDrop, ShutdownToken};
use crate::tasks::tokio::{AmsRequestReader, AmsResponseWriter};
use crate::tasks::{AdsRequest, Registry};
use std::fmt;
use std::io;
#[cfg(unix)]
use std::path::Path;
use std::time::Duration;
use tcads_core::protocol::{PortConnectRequest, PortConnectResponse};
use tcads_core::{AmsAddr, AmsPort};
#[cfg(unix)]
use tcads_io::tokio::UnixAmsStream;
use tcads_io::tokio::{AmsReader, AmsWriter, TcpAmsStream};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::ToSocketAddrs;
use tokio::sync::mpsc::UnboundedReceiver as Receiver;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::task::{JoinError, JoinHandle};

/// A Tokio ADS server device.
///
/// [`AdsDevice`] registers a port on an AMS router and receives the ADS requests that clients
/// send to that port. Each request arrives as an [`AdsRequest`] that carries the parsed request
/// and the [`Responder`](crate::tasks::responder::Responder) that answers it.
///
/// It works like the [blocking `AdsDevice`](crate::devices::blocking::AdsDevice), and the two use
/// the same [`AdsRequest`], [`Responder`](crate::tasks::responder::Responder) and
/// [`Notifier`](crate::tasks::Notifier). Answering a request and sending a sample only put a
/// frame in a queue, so they never wait and need no `.await`.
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
/// use tcads_server::devices::tokio::AdsDevice;
/// use std::time::Duration;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // Register port 26777 on the local router at 127.0.0.1:48898 or "/run/ams/tcsyssrv.ams.sock"
/// let server = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
///
/// // Register on a router at a specific address using TCP
/// let server = AdsDevice::bind_tcp("192.168.1.50:48898", 26777, Duration::from_secs(5)).await?;
/// # Ok(())
/// # }
/// ```
///
/// ### 2. Connecting directly to a remote router
///
/// Use [`bind_remote`](Self::bind_remote) when no local router is present. The source address
/// must be pre-configured as a static route on the remote router, see
/// [`bind_remote`](Self::bind_remote) for details.
///
/// # Handling Requests
///
/// Call [`recv`](Self::recv) in a loop, and answer each request through its responder. A responder
/// that is dropped without an answer replies `AdsErrDeviceSrvNotSupp`, so the client is never left
/// waiting for its timeout.
///
/// ```no_run
/// use tcads_core::{AdsReturnCode, AdsState};
/// use tcads_server::devices::tokio::AdsDevice;
/// use tcads_server::tasks::tokio::AdsRequest;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let mut server = AdsDevice::bind(26777, None).await?;
/// let mut state = (AdsState::Run, 0);
///
/// while let Ok(request) = server.recv().await {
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
/// # Ok(())
/// # }
/// ```
///
/// A request that takes a while holds up the ones behind it. Move its responder into a task and
/// answer it there:
///
/// ```no_run
/// # use tcads_server::devices::tokio::AdsDevice;
/// # use tcads_server::tasks::tokio::AdsRequest;
/// # async fn fetch(length: u32) -> Vec<u8> { vec![0; length as usize] }
/// # async fn serve(mut server: AdsDevice) {
/// while let Ok(request) = server.recv().await {
///     if let AdsRequest::Read { length, responder, .. } = request {
///         tokio::spawn(async move {
///             let data = fetch(length).await;
///             let _ = responder.ok(data);
///         });
///     }
/// }
/// # }
/// ```
///
/// # Notifications
///
/// Answering [`AdsRequest::AddNotification`] with `ok` returns a
/// [`Notifier`](crate::tasks::Notifier), which sends samples to that client until either side
/// ends the subscription.
///
/// # Tasks
///
/// `AdsDevice` starts a reader task and a writer task on the current runtime. The reader parses
/// incoming frames into requests and answers malformed or unsupported requests itself. The writer
/// sends every response in the order it was given. `AdsDevice` is not [`Clone`]: it has a single
/// owner, and dropping it is the end of the server.
///
/// # Shutdown
///
/// Call [`shutdown`](Self::shutdown), or [`ShutdownToken::shutdown`] from another task, to send a
/// `PortClose` to the router. [`recv`](Self::recv) returns
/// [`Error::Disconnected`](crate::Error::Disconnected) once the router closes the connection, and
/// [`join`](Self::join) waits for both tasks and returns why the connection ended.
///
/// Requests without an answer at that point are answered `AdsErrDeviceAborted`, whether they are
/// still waiting to be received or their responder is held somewhere. The ones still waiting are
/// never handed to you, so a write whose client was told it failed is not applied. Answering one
/// you already hold returns [`Error::Disconnected`](crate::Error::Disconnected). The same happens
/// when the connection is lost. Every subscriber gets a last sample without data, which tells it
/// that the subscription ended.
///
/// Dropping the device shuts it down as well, so an early return from your server does not leave
/// the port registered. It does not wait for the last frames to be sent, and they are lost if the
/// runtime stops first. If the program is about to exit, call [`shutdown`](Self::shutdown) and
/// [`join`](Self::join) instead, or clients may not get them.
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
    /// bounds the connect, and then the wait for the router's answer.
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
    /// use tcads_server::devices::tokio::AdsDevice;
    /// use std::time::Duration;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let server = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
    /// println!("Listening on {}", server.source());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bind(
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let port = port.into();
        let timeout = timeout.into();

        #[cfg(unix)]
        match Self::bind_uds("/run/ams/tcsyssrv.ams.sock", port, timeout).await {
            Ok(device) => return Ok(device),
            Err(crate::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) => {}
            Err(e) => return Err(e),
        }

        Self::bind_tcp("127.0.0.1:48898", port, timeout).await
    }

    /// Registers `port` on an AMS router at `addr` over TCP.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake for `port`. The `timeout`
    /// bounds the connect, and then the wait for the router's answer. See [`bind`](Self::bind)
    /// for the errors the handshake can return.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::tokio::AdsDevice;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let server = AdsDevice::bind_tcp("127.0.0.1:48898", 26777, None).await?;
    /// println!("Listening on {}", server.source());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bind_tcp(
        addr: impl ToSocketAddrs,
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let port = port.into();
        let timeout = timeout.into();
        let (reader, writer) = Self::connect_tcp(addr, timeout).await?.into_split();
        Self::register(reader, writer, port, timeout).await
    }

    /// Registers `port` on a local AMS router over a Unix Domain Socket.
    ///
    /// Performs a [`PortConnect`](PortConnectRequest) handshake for `port`. Unlike in the blocking
    /// device, the `timeout` bounds the connect as well as the wait for the router's answer. See
    /// [`bind`](Self::bind) for the errors the handshake can return.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::tokio::AdsDevice;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let server = AdsDevice::bind_uds("/run/ams/tcsyssrv.ams.sock", 26777, None).await?;
    /// println!("Listening on {}", server.source());
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(unix)]
    pub async fn bind_uds(
        path: impl AsRef<Path>,
        port: impl Into<AmsPort>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let port = port.into();
        let timeout = timeout.into();
        let stream = match timeout {
            Some(timeout) => UnixAmsStream::connect_timeout(path, timeout).await?,
            None => UnixAmsStream::connect(path).await?,
        };
        let (reader, writer) = stream.into_split();
        Self::register(reader, writer, port, timeout).await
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
    /// use tcads_server::devices::tokio::AdsDevice;
    /// use tcads_core::AmsAddr;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// // Source Net ID must match the static route entry on the remote router.
    /// // The port is the one clients will address this server on.
    /// let source: AmsAddr = "192.168.1.10.1.1:26777".parse()?;
    /// let server = AdsDevice::bind_remote("192.168.1.120:48898", source, None).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bind_remote(
        addr: impl ToSocketAddrs,
        source: impl Into<AmsAddr>,
        timeout: impl Into<Option<Duration>>,
    ) -> crate::Result<Self> {
        let source = source.into();
        if source.port() == AmsPort::new(0) {
            return Err(crate::Error::InvalidSource(source));
        }

        let timeout = timeout.into();
        let (reader, writer) = Self::connect_tcp(addr, timeout).await?.into_split();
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
    /// # Panics
    ///
    /// If called outside a Tokio runtime.
    ///
    /// # Example
    ///
    /// ```no_run ignore
    /// use tcads_io::tokio::{AmsReader, AmsWriter};
    /// use tcads_server::devices::tokio::AdsDevice;
    ///
    /// let reader = AmsReader::new(/* your reader */);
    /// let writer = AmsWriter::new(/* your writer */);
    /// let source = "192.168.1.10.1.1:26777".parse()?;
    /// let server = AdsDevice::new(reader, writer, source);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new<R, W>(reader: AmsReader<R>, writer: AmsWriter<W>, source: impl Into<AmsAddr>) -> Self
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let source = source.into();

        let (write_tx, writer) = AmsResponseWriter::spawn(writer);
        let registry = Registry::new(write_tx);
        let token = ShutdownToken::new(registry.clone(), source.port());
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
    /// [`recv`](Self::recv) returns [`Error::Disconnected`](crate::Error::Disconnected) once the
    /// router closes the connection. Calling this more than once, or after the connection has
    /// ended, does nothing.
    ///
    /// This only queues the frame, so it does not need an `.await`. To wait until the connection
    /// has ended, call [`join`](Self::join) afterwards.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_server::devices::tokio::AdsDevice;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let server = AdsDevice::bind(26777, None).await?;
    /// server.shutdown();
    /// server.join().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn shutdown(&self) {
        self.token.0.shutdown();
    }

    /// Returns a token that can shut this device down from anywhere, such as another task.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::time::Duration;
    /// use tcads_server::devices::tokio::AdsDevice;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut server = AdsDevice::bind(26777, None).await?;
    /// let token = server.shutdown_token();
    ///
    /// tokio::spawn(async move {
    ///     tokio::time::sleep(Duration::from_secs(60)).await;
    ///     token.shutdown();
    /// });
    ///
    /// while let Ok(request) = server.recv().await {
    ///     // ...
    /// #   drop(request);
    /// }
    /// server.join().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn shutdown_token(&self) -> ShutdownToken {
        self.token.0.clone()
    }

    /// Waits for the connection to end and returns why it ended.
    ///
    /// Waits until the connection closes, so call [`shutdown`](Self::shutdown) first unless
    /// the other side is expected to close it. When `join` returns, both tasks have ended,
    /// so it is safe to [`bind`](Self::bind) the same port again.
    ///
    /// If the returned future is dropped before it finishes, for example by a timeout, the
    /// device is dropped with it and shuts down.
    ///
    /// # Errors
    ///
    /// The error the reader task stopped with, such as an I/O error on the connection.
    /// A connection the router closed normally returns `Ok(())`.
    ///
    /// # Panics
    ///
    /// If the reader or writer task panicked, the panic is resumed here.
    pub async fn join(self) -> crate::Result<()> {
        // The other fields, and with them the shutdown on drop, live until this returns.
        let Self { reader, writer, .. } = self;

        let result = reader.await.unwrap_or_else(|e| Err(task_error(e)));

        // The reader closed the registry on its way out, so the writer stops as well.
        writer.await.map_err(task_error)?;
        result
    }

    /// Returns the address of this server: the address clients send requests to.
    pub fn source(&self) -> AmsAddr {
        self.source
    }

    /// Waits for the next request.
    ///
    /// Requests aborted by a shutdown or a lost connection are skipped.
    ///
    /// For a limit on the wait, wrap this in [`tokio::time::timeout`].
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) once the connection has ended.
    ///
    /// # Cancel safety
    ///
    /// This method is cancel safe. If it is used in [`tokio::select!`] and another branch
    /// finishes first, no request is lost.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_core::AdsState;
    /// use tcads_server::devices::tokio::AdsDevice;
    /// use tcads_server::tasks::tokio::AdsRequest;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut server = AdsDevice::bind(26777, None).await?;
    ///
    /// loop {
    ///     tokio::select! {
    ///         request = server.recv() => match request? {
    ///             AdsRequest::ReadState(resp) => resp.ok(AdsState::Run, 0)?,
    ///             _ => {}
    ///         },
    ///         _ = tokio::signal::ctrl_c() => break,
    ///     }
    /// }
    ///
    /// server.shutdown();
    /// server.join().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn recv(&mut self) -> crate::Result<AdsRequest> {
        while let Some(request) = self.request_rx.recv().await {
            if request.is_live() {
                return Ok(request);
            }
        }
        Err(crate::Error::Disconnected)
    }

    /// Returns the next request if one is waiting, or `None` if there is none yet.
    ///
    /// Requests aborted by a shutdown or a lost connection are skipped.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) once the connection has ended.
    pub fn try_recv(&mut self) -> crate::Result<Option<AdsRequest>> {
        loop {
            match self.request_rx.try_recv() {
                Ok(request) if request.is_live() => return Ok(Some(request)),
                Ok(_) => {}
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err(crate::Error::Disconnected),
            }
        }
    }

    /// Runs the handshake for `port`, and starts the device with the address the router assigns.
    async fn register<R, W>(
        mut reader: AmsReader<R>,
        mut writer: AmsWriter<W>,
        port: AmsPort,
        timeout: Option<Duration>,
    ) -> crate::Result<Self>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let handshake = Self::handshake(&mut reader, &mut writer, port);
        let addr = match timeout {
            Some(timeout) => tokio::time::timeout(timeout, handshake)
                .await
                .map_err(|_| crate::Error::PortConnectTimeout { port })??,
            None => handshake.await?,
        };
        Ok(Self::new(reader, writer, addr))
    }

    /// Asks the AMS router for `port` and returns the address it assigns.
    async fn handshake<R, W>(
        reader: &mut AmsReader<R>,
        writer: &mut AmsWriter<W>,
        port: AmsPort,
    ) -> crate::Result<AmsAddr>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        writer
            .write_frame(&PortConnectRequest::new(port).into_frame())
            .await?;

        let frame = match reader.read_frame().await {
            Ok(frame) => frame,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(crate::Error::PortConnectClosed { port });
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
    /// same as [`tokio::net::TcpStream::connect`] does without one.
    async fn connect_tcp(
        addr: impl ToSocketAddrs,
        timeout: Option<Duration>,
    ) -> crate::Result<TcpAmsStream> {
        let Some(timeout) = timeout else {
            return Ok(TcpAmsStream::connect(addr).await?);
        };

        let mut last_err = None;
        for addr in tokio::net::lookup_host(addr).await? {
            match TcpAmsStream::connect_timeout(&addr, timeout).await {
                Ok(stream) => return Ok(stream),
                Err(e) => last_err = Some(e),
            }
        }
        Err(crate::Error::from(last_err.unwrap_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "could not resolve address")
        })))
    }
}

/// Resumes the panic of a task. Without one, the runtime stopped the task, and the connection is
/// gone.
fn task_error(e: JoinError) -> crate::Error {
    match e.try_into_panic() {
        Ok(panic) => std::panic::resume_unwind(panic),
        Err(_) => crate::Error::Disconnected,
    }
}

impl fmt::Debug for AdsDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdsDevice")
            .field("source", &self.source)
            .finish()
    }
}
