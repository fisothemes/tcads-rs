use super::reader::AmsReader;
use super::traits::WriteAllVectored;
use super::writer::AmsWriter;
use std::io::{self, IoSlice, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
#[cfg(unix)]
use std::os::unix::net::SocketAddr as UnixSocketAddr;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(unix)]
use std::path::Path;
use std::time::Duration;
use tcads_core::{AMS_FRAME_MAX_LEN, AmsFrame, AmsTcpHeader};

/// A stream wrapper for communicating with an AMS Router over any transport.
///
/// This struct serves as the main entry point for an ADS connection. It wraps a raw byte stream
/// and provides methods to read and write [`AmsFrame`]s.
///
/// While the default transport is a [`TcpStream`], this struct is generic over
/// any type `S` that implements [`Read`] and [`Write`]. This allows you to route AMS frames
/// over TLS, Serial Ports, Unix Domain Sockets, or in-memory buffers for testing.
///
/// # Example (Custom Stream)
///
/// ```
/// use std::io::Cursor;
/// use tcads_io::blocking::AmsStream;
/// use tcads_core::{AmsCommand, AmsFrame};
///
/// // Wrap any Read + Write object (e.g. an in-memory buffer)
/// let mut mock_socket = Cursor::new(Vec::new());
/// let mut stream = AmsStream::new(mock_socket);
///
/// let frame = AmsFrame::new(AmsCommand::PortConnect, [0x00, 0x00]);
/// stream.write_frame(&frame).unwrap();
/// ```
pub struct AmsStream<S: Read + Write = TcpStream> {
    stream: S,
}

impl<S: Read + Write> AmsStream<S> {
    /// Creates a new instance of the AmsStream given a stream.
    pub fn new(stream: S) -> Self {
        Self { stream }
    }

    /// Reads a frame directly from the stream without internal buffering.
    ///
    /// # Note
    ///
    /// This function performs two read calls (one for the header, one for the payload).
    /// If you are reading frames in a tight loop, prefer using [`split`](AmsStream::split)
    /// or [`try_split`](AmsStream::try_split) to get an [`AmsReader`], which buffers reads
    /// to minimise system calls.
    pub fn read_frame(&mut self) -> io::Result<AmsFrame> {
        let mut header_buf = [0u8; AmsTcpHeader::LENGTH];
        self.stream.read_exact(&mut header_buf)?;
        let header = AmsTcpHeader::from(header_buf);

        let payload_len = header.length() as usize;
        if payload_len > AMS_FRAME_MAX_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Payload too large: {} bytes (max {})",
                    payload_len, AMS_FRAME_MAX_LEN
                ),
            ));
        }

        let mut payload = vec![0u8; payload_len];
        self.stream.read_exact(&mut payload)?;

        Ok(AmsFrame::from_parts(header, payload))
    }

    /// Writes a frame directly to the stream using vectored I/O.
    ///
    /// This method attempts to send the header and payload in a single system call
    /// (if supported by the OS) to avoid TCP fragmentation or Nagle's algorithm delays.
    pub fn write_frame(&mut self, frame: &AmsFrame) -> io::Result<()> {
        let header_bytes = frame.header().to_bytes();
        let mut bufs = [IoSlice::new(&header_bytes), IoSlice::new(frame.payload())];

        WriteAllVectored::write_all_vectored(&mut self.stream, &mut bufs)?;
        self.stream.flush()
    }

    /// Consumes the AmsStream and returns the underlying stream.
    pub fn into_inner(self) -> S {
        self.stream
    }

    /// Returns a reference to the underlying stream.
    pub fn get_ref(&self) -> &S {
        &self.stream
    }

    /// Returns a mutable reference to the underlying stream
    pub fn get_mut(&mut self) -> &mut S {
        &mut self.stream
    }
}

impl<S: Read + Write + Clone> AmsStream<S> {
    /// Splits the stream into a buffered Reader and buffered Writer.
    pub fn split<R: Read, W: Write>(self) -> (AmsReader<S>, AmsWriter<S>) {
        (
            AmsReader::new(self.stream.clone()),
            AmsWriter::new(self.stream),
        )
    }
}

impl AmsStream<TcpStream> {
    /// Connects to an AMS router at the specified address.
    ///
    /// This convenience method that:
    ///
    /// 1. Establishes a [`TcpStream`] connection.
    /// 2. **Disables Nagle's algorithm** (`set_nodelay(true)`). This is critical for ADS
    ///    performance, preventing 200ms latency spikes on small Read/Write requests.
    /// 3. Wraps the stream in an [`AmsStream`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_io::blocking::TcpAmsStream;
    ///
    /// let stream = TcpAmsStream::connect("127.0.0.1:48898").unwrap();
    /// ```
    pub fn connect<A: std::net::ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        stream.set_nodelay(true)?;
        Ok(Self::new(stream))
    }

    /// Connects to an AMS router at a specified address with a timeout.
    ///
    /// Unlike [`connect`](Self::connect), `connect_timeout` takes a single [`SocketAddr`]
    /// since timeout must be applied to individual addresses.
    ///
    /// It is an error to pass a zero Duration to this function.
    ///
    /// This method uses the [`TcpStream::connect_timeout`] internally and disables Nagle's algorithm
    /// via [`set_nodelay(true)`](TcpStream::set_nodelay).
    ///
    /// # Note
    ///
    /// [`TcpStream::connect_timeout`] does not correspond to a single system call.
    /// It instead calls [`TcpStream::connect`] in nonblocking mode and then uses an OS-specific
    /// mechanism to await the completion of the connection request.
    pub fn connect_timeout(addr: &SocketAddr, timeout: Duration) -> io::Result<Self> {
        let stream = TcpStream::connect_timeout(addr, timeout)?;
        stream.set_nodelay(true)?;
        Ok(Self::new(stream))
    }

    /// Splits the `TcpStream` into a buffered Reader and buffered Writer.
    ///
    /// This allows reading and writing to occur on separate threads or logic paths.
    pub fn try_split(self) -> io::Result<(AmsReader<TcpStream>, AmsWriter<TcpStream>)> {
        Ok((
            AmsReader::new(self.stream.try_clone()?),
            AmsWriter::new(self.stream),
        ))
    }

    /// Disables Nagle's algorithm (TCP_NODELAY).
    ///
    /// **Recommendation:** Set this to `true` for ADS to avoid 200ms latency on small requests.
    pub fn set_nodelay(&self, nodelay: bool) -> io::Result<()> {
        self.stream.set_nodelay(nodelay)
    }

    /// Sets the read timeout for the underlying stream.
    pub fn set_read_timeout(&self, dur: impl Into<Option<Duration>>) -> io::Result<()> {
        self.stream.set_read_timeout(dur.into())
    }

    /// Returns the read timeout of the underlying stream.
    ///
    /// If the timeout is [`None`], then [`read_frame`](Self::read_frame) calls will block indefinitely
    pub fn read_timeout(&self) -> io::Result<Option<Duration>> {
        self.stream.read_timeout()
    }

    /// Sets the write timeout for the underlying stream.
    pub fn set_write_timeout(&self, dur: impl Into<Option<Duration>>) -> io::Result<()> {
        self.stream.set_write_timeout(dur.into())
    }

    /// Returns the write timeout of the underlying stream.
    ///
    /// If the timeout is [`None`], then [`write_frame`](Self::write_frame) calls will block indefinitely
    pub fn write_timeout(&self) -> io::Result<Option<Duration>> {
        self.stream.write_timeout()
    }

    /// Returns the socket address of the remote peer of this TCP connection.
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.stream.peer_addr()
    }

    // Returns the socket address of the local half of this TCP connection
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.stream.local_addr()
    }

    /// Shuts down the read, write, or both halves of this connection.
    /// This function will cause all pending and future I/O on the specified
    /// portions to return immediately with an appropriate value
    /// (see documentation for [`Shutdown`]).
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.stream.shutdown(how)
    }
}

#[cfg(unix)]
impl AmsStream<UnixStream> {
    /// Connects to an AMS router over a Unix Domain Socket.
    ///
    /// Beckhoff RT Linux or TwinCAT/BSD don't use TCP to communicate with the local AMS router.
    /// They use UDS (Unix Domain Socket). Use this transport when running as a local client on
    /// systems.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use tcads_io::blocking::AmsStream;
    /// use std::os::unix::net::UnixStream;
    ///
    /// let stream = AmsStream::<UnixStream>::connect("/run/ams/tcsyssrv.ams.sock")?;
    /// # Ok::<(), std::io::Error>(())
    /// ```
    ///
    /// # Note
    ///
    /// There is no `connect_timeout` variant. `UnixStream`'s blocking
    /// `connect` has no timeout parameter, and emulating one requires a
    /// non-blocking connect plus `poll`. If you need a bounded connect,
    /// either use the Tokio variant (whose `connect` is async and easily
    /// wrapped in [`tokio::time::timeout`]) or drive the socket yourself.
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self::new(UnixStream::connect(path)?))
    }

    /// Splits the `UnixStream` into a buffered reader and writer.
    ///
    /// Like `TcpStream`, `UnixStream` does not implement `Clone`, so the
    /// generic [`split`](AmsStream::split) is unavailable, and this uses
    /// [`UnixStream::try_clone`] instead.
    pub fn try_split(self) -> io::Result<(AmsReader<UnixStream>, AmsWriter<UnixStream>)> {
        Ok((
            AmsReader::new(self.stream.try_clone()?),
            AmsWriter::new(self.stream),
        ))
    }

    /// Sets the read timeout for the underlying stream.
    pub fn set_read_timeout(&self, dur: impl Into<Option<Duration>>) -> io::Result<()> {
        self.stream.set_read_timeout(dur.into())
    }

    /// Returns the read timeout of the underlying stream.
    ///
    /// If the timeout is [`None`], then [`read_frame`](Self::read_frame) calls will block indefinitely
    pub fn read_timeout(&self) -> io::Result<Option<Duration>> {
        self.stream.read_timeout()
    }

    /// Sets the write timeout for the underlying stream.
    pub fn set_write_timeout(&self, dur: impl Into<Option<Duration>>) -> io::Result<()> {
        self.stream.set_write_timeout(dur.into())
    }

    /// Returns the write timeout of the underlying stream.
    ///
    /// If the timeout is [`None`], then [`write_frame`](Self::write_frame) calls will block indefinitely
    pub fn write_timeout(&self) -> io::Result<Option<Duration>> {
        self.stream.write_timeout()
    }

    /// Returns the address of the remote half of the connection.
    ///
    /// Returns [`std::os::unix::net::SocketAddr`], which is a **different
    /// type** from the [`std::net::SocketAddr`] returned by
    /// [`AmsStream::<TcpStream>::peer_addr`]. The two are not interchangeable.
    pub fn peer_addr(&self) -> io::Result<UnixSocketAddr> {
        self.stream.peer_addr()
    }

    /// Returns the address of the local half of the connection.
    ///
    /// See [`peer_addr`](Self::peer_addr) for the type caveat.
    pub fn local_addr(&self) -> io::Result<UnixSocketAddr> {
        self.stream.local_addr()
    }

    /// Shuts down the read, write, or both halves of the connection.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.stream.shutdown(how)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tcads_core::AmsCommand;

    #[test]
    fn test_stream_generic_read_write() {
        let incoming_data = vec![
            0x00, 0x10, // Command: Port Connect (0x1000)
            0x02, 0x00, 0x00, 0x00, // Length: 2 bytes
            0x01, 0x01, // Payload: 01 01
        ];

        let mock_socket = Cursor::new(incoming_data);
        let mut stream = AmsStream::new(mock_socket);

        let received = stream.read_frame().expect("Read should succeed");
        assert_eq!(received.header().command(), AmsCommand::PortConnect);
        assert_eq!(received.payload(), &[0x01, 0x01]);

        let resp_frame = AmsFrame::new(AmsCommand::PortClose, vec![0xFF]);
        stream
            .write_frame(&resp_frame)
            .expect("Write should succeed");

        // 3. Verify underlying buffer content
        let underlying = stream.into_inner();
        let buffer = underlying.into_inner(); // Extract Vec from Cursor

        let expected_tail = [
            0x01, 0x00, // Command: Port Close (0x0001)
            0x01, 0x00, 0x00, 0x00, // Length: 1 byte
            0xFF, // Payload: FF
        ];

        assert_eq!(&buffer[8..], expected_tail);
    }
}
