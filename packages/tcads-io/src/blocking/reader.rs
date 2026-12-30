use std::io::{self, BufRead, BufReader, Read};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;
use tcads_core::{AMS_FRAME_MAX_LEN, AmsFrame, AmsTcpHeader};

/// A buffered reader specialised for parsing AMS frames from a byte stream.
///
/// This struct wraps an underlying reader in a [`BufReader`] to minimise system calls
/// when reading the [AMS/TCP header](AmsTcpHeader) (6 bytes) and variable-length payload.
pub struct AmsReader<R: Read = TcpStream> {
    reader: BufReader<R>,
}

impl<R: Read> AmsReader<R> {
    /// Creates a new AmsReader with [default buffering](BufReader::new).
    pub fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
        }
    }

    /// Creates a new AmsReader with a specific buffer capacity.
    pub fn with_capacity(reader: R, capacity: usize) -> Self {
        Self {
            reader: BufReader::with_capacity(capacity, reader),
        }
    }

    /// Reads a single AMS frame from the underlying stream.
    pub fn read_frame(&mut self) -> io::Result<AmsFrame> {
        if self.reader.fill_buf()?.is_empty() {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }

        let mut header_buf = [0u8; AmsTcpHeader::LENGTH];
        self.reader.read_exact(&mut header_buf)?;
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
        self.reader.read_exact(&mut payload)?;

        Ok(AmsFrame::from_parts(header, payload))
    }

    /// Reads the next frame, or returns [`None`] if the connection was closed after the last one.
    fn next_frame(&mut self) -> Option<io::Result<AmsFrame>> {
        match self.reader.fill_buf() {
            Ok([]) => None,
            Ok(_) => Some(self.read_frame()),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => None,
            Err(e) => Some(Err(e)),
        }
    }

    /// Returns an iterator over incoming frames.
    ///
    /// It ends when the connection is closed. If that happens in the middle of a frame, it returns
    /// an [`UnexpectedEof`](io::ErrorKind::UnexpectedEof) error first.
    ///
    /// This is analogous to [`TcpListener::incoming()`](std::net::TcpListener::incoming), but for AMS frames.
    ///
    /// # Example
    /// ```no_run
    /// use tcads_io::blocking::AmsStream;
    /// use tcads_core::{AmsCommand, ProtocolError};
    ///
    /// fn run_client(tcp: std::net::TcpStream) -> Result<(), Box<dyn std::error::Error>> {
    ///     let stream = AmsStream::new(tcp);
    ///     let (reader, mut writer) = stream.try_split()?;
    ///
    ///     // "TcpListener" style loop
    ///     for frame_res in reader.incoming() {
    ///         // 1. Check for transport errors
    ///         let frame = frame_res?;
    ///
    ///         // 2. User decides how to deal with the frame
    ///         match frame.header().command() {
    ///             AmsCommand::AdsCommand => {
    ///                 println!("Got ADS packet, invoking dispatcher...");
    ///             },
    ///             AmsCommand::RouterNotification => {
    ///                 println!("Router state changed!");
    ///             },
    ///             AmsCommand::PortConnect => {
    ///                 println!("Received Port Connect response");
    ///             },
    ///             cmd => {
    ///                 println!("Received unknown command: {:?}", cmd);
    ///             }
    ///         }
    ///     }
    ///
    ///     Ok(())
    /// }
    /// ```
    pub fn incoming(self) -> AmsIncoming<R> {
        AmsIncoming { reader: self }
    }

    /// Unlike [`AmsReader::incoming`], this borrows the reader mutably, returning an iterator
    /// over incoming frames.
    ///
    /// Useful for temporary read loops where you need the socket back.
    pub fn incoming_mut(&mut self) -> AmsIncomingMut<'_, R> {
        AmsIncomingMut { reader: self }
    }

    /// Consumes the AmsReader, returning the underlying reader.
    ///
    /// # Note
    ///
    /// Any leftover data in the internal buffer is lost.
    /// Therefore, a following read from the underlying reader may lead to data loss
    pub fn into_inner(self) -> R {
        self.reader.into_inner()
    }

    /// Returns a reference to the underlying reader.
    ///
    /// # Note
    ///
    /// It is inadvisable to directly read from the underlying reader
    pub fn get_ref(&self) -> &R {
        self.reader.get_ref()
    }

    /// Returns a mutable reference to the underlying reader.
    ///
    /// # Note
    ///
    /// It is inadvisable to directly read from the underlying reader.
    pub fn get_mut(&mut self) -> &mut R {
        self.reader.get_mut()
    }
}

impl AmsReader<TcpStream> {
    /// Set read timeout for [`TcpStream`].
    ///
    /// If the value specified is [`None`], then read calls will block indefinitely.
    /// An [`Err`] is returned if the zero [`Duration`] is passed to this method.
    pub fn set_read_timeout(&mut self, dur: impl Into<Option<Duration>>) -> io::Result<()> {
        self.reader.get_mut().set_read_timeout(dur.into())
    }

    /// Returns the read timeout of the underlying stream.
    ///
    /// If the timeout is [`None`], then [`read_frame`](Self::read_frame) calls will block indefinitely
    pub fn timeout(&self) -> io::Result<Option<Duration>> {
        self.reader.get_ref().read_timeout()
    }

    /// Returns the socket address of the remote peer of this TCP connection.
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.reader.get_ref().peer_addr()
    }

    /// Returns the socket address of the local half of this TCP connection
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.reader.get_ref().local_addr()
    }

    /// Shuts down the read, write, or both halves of this connection.
    /// This function will cause all pending and future I/O on the specified
    /// portions to return immediately with an appropriate value
    /// (see documentation for [`Shutdown`]).
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.reader.get_ref().shutdown(how)
    }
}

/// An iterator that yields `std::io::Result<AmsFrame>` from the underlying stream.
pub struct AmsIncoming<R: Read> {
    reader: AmsReader<R>,
}
impl<R: Read> Iterator for AmsIncoming<R> {
    type Item = io::Result<AmsFrame>;

    fn next(&mut self) -> Option<Self::Item> {
        self.reader.next_frame()
    }
}

/// A borrowing iterator that yields `std::io::Result<AmsFrame>` from the underlying stream.
pub struct AmsIncomingMut<'a, R: Read> {
    reader: &'a mut AmsReader<R>,
}

impl<'a, R: Read> Iterator for AmsIncomingMut<'a, R> {
    type Item = io::Result<AmsFrame>;

    fn next(&mut self) -> Option<Self::Item> {
        self.reader.next_frame()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tcads_core::AmsCommand;

    #[test]
    fn read_frame_reads_one_frame() {
        let data = AmsFrame::new(AmsCommand::PortConnect, [0x01, 0x02]).to_vec();
        let mut cursor = Cursor::new(data);
        let mut reader = AmsReader::new(&mut cursor);

        let frame = reader.read_frame().expect("Should read valid frame");

        assert_eq!(frame.header().command(), AmsCommand::PortConnect);
        assert_eq!(frame.header().length(), 2);
        assert_eq!(frame.payload(), &[0x01, 0x02]);
    }

    #[test]
    fn test_incoming_iterator() {
        let mut data = Vec::new();
        data.extend_from_slice(&AmsFrame::new(AmsCommand::AdsCommand, [0xAA]).to_vec());
        data.extend_from_slice(&AmsFrame::new(AmsCommand::GetLocalNetId, [0xBB, 0xCC]).to_vec());

        let cursor = Cursor::new(data);
        let reader = AmsReader::new(cursor);
        let mut iter = reader.incoming();

        let f1 = iter
            .next()
            .expect("Should have frame 1")
            .expect("Should be Ok");
        assert_eq!(f1.header().command(), AmsCommand::AdsCommand);
        assert_eq!(f1.payload(), &[0xAA]);

        let f2 = iter
            .next()
            .expect("Should have frame 2")
            .expect("Should be Ok");
        assert_eq!(f2.header().command(), AmsCommand::GetLocalNetId);
        assert_eq!(f2.payload(), &[0xBB, 0xCC]);

        assert!(iter.next().is_none(), "Iterator should end on EOF");
    }

    #[test]
    fn incoming_returns_an_error_for_a_part_of_a_frame() {
        let frame = AmsFrame::new(AmsCommand::AdsCommand, [1, 2, 3, 4]).to_vec();

        // Cut in the header, right after it, and in the data.
        for length in [1, 5, 6, 9] {
            let data = [&frame[..], &frame[..length]].concat();
            let mut reader = AmsReader::new(Cursor::new(data));

            let results: Vec<_> = reader.incoming_mut().collect();
            assert_eq!(results.len(), 2, "cut after {length} bytes");
            assert!(results[0].is_ok());
            let error = results[1].as_ref().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        }
    }

    #[test]
    fn incoming_is_empty_for_a_closed_connection() {
        assert!(AmsReader::new(io::empty()).incoming().next().is_none());
    }

    #[test]
    fn test_unexpected_eof() {
        let mut data = AmsFrame::new(AmsCommand::AdsCommand, [0x01, 0x02, 0x03, 0x04]).to_vec();
        data.pop();
        data.pop();

        let cursor = Cursor::new(data);
        let mut reader = AmsReader::new(cursor);

        let result = reader.read_frame();

        assert!(result.is_err());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }
}
