use crate::partial_frame::PartialFrame;
use futures::stream::Stream;
use std::future::poll_fn;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tcads_core::AmsFrame;
use tokio::io::{self, AsyncRead, AsyncWriteExt, BufReader, ReadBuf};
use tokio::net::TcpStream;

/// A buffered reader specialised for parsing AMS frames from an asynchronous byte stream.
///
/// This struct wraps an underlying async reader in a [`BufReader`] to minimise system calls
/// when reading the 6-byte [AMS/TCP header](tcads_core::AmsTcpHeader) and the variable-length payload.
pub struct AmsReader<R: AsyncRead + Unpin = TcpStream> {
    reader: BufReader<R>,
    partial: PartialFrame,
}

impl<R: AsyncRead + Unpin> AmsReader<R> {
    /// Creates a new AmsReader with [default buffering](BufReader::new).
    pub fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            partial: PartialFrame::default(),
        }
    }

    /// Creates a new [`AmsReader`] with a specific buffer capacity.
    pub fn with_capacity(reader: R, capacity: usize) -> Self {
        Self {
            reader: BufReader::with_capacity(capacity, reader),
            partial: PartialFrame::default(),
        }
    }

    /// Reads a single AMS frame from the underlying stream.
    ///
    /// This method performs the following steps:
    /// 1. Checks for EOF (returns `UnexpectedEof` if the stream is closed cleanly at the start).
    /// 2. Reads the 6-byte AMS/TCP header.
    /// 3. Validates the payload length against [`AMS_FRAME_MAX_LEN`](tcads_core::AMS_FRAME_MAX_LEN).
    /// 4. Reads the exact payload size into a vector.
    ///
    /// # Cancel safety
    ///
    /// This method is cancel safe. If the future is dropped before it finishes, for example by a
    /// timeout, the next call carries on with the same frame.
    pub async fn read_frame(&mut self) -> io::Result<AmsFrame> {
        poll_fn(|cx| self.poll_frame(cx)).await
    }

    /// Reads as much of the current frame as there is. What was read so far stays in
    /// `self.partial`.
    fn poll_frame(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<AmsFrame>> {
        loop {
            let mut buf = ReadBuf::new(self.partial.unfilled());
            ready!(Pin::new(&mut self.reader).poll_read(cx, &mut buf))?;
            let n = buf.filled().len();
            if let Some(frame) = self.partial.advance(n)? {
                return Poll::Ready(Ok(frame));
            }
        }
    }

    /// Consumes this AmsReader, returning the underlying reader.
    ///
    /// # Note
    ///
    /// Any leftover data in the internal buffer is discarded, and so is a frame that was only
    /// partly read.
    pub fn into_inner(self) -> R {
        self.reader.into_inner()
    }

    /// Returns a reference to the underlying reader.
    ///
    /// # Note
    ///
    /// It is not advisable to directly read from the underlying reader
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
    /// Returns the socket address of the remote peer of this TCP connection.
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.reader.get_ref().peer_addr()
    }

    /// Returns the socket address of the local half of this TCP connection
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.reader.get_ref().local_addr()
    }

    /// Shuts down the output stream, ensuring that the value can be dropped cleanly.
    ///
    /// See [`AsyncWriteExt::shutdown`] for more details.
    pub async fn shutdown(&mut self) -> io::Result<()> {
        self.reader.get_mut().shutdown().await
    }
}

impl<R: AsyncRead + Unpin> Stream for AmsReader<R> {
    type Item = io::Result<AmsFrame>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match ready!(self.poll_frame(cx)) {
            // EOF is expected when the connection is closed
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Poll::Ready(None),
            result => Poll::Ready(Some(result)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::time::Duration;
    use tcads_core::{AMS_FRAME_MAX_LEN, AmsCommand, AmsTcpHeader};
    use tokio_test::io::Builder;

    #[tokio::test]
    async fn read_fragmented_frame() {
        let header_part1 = [0x00, 0x10, 0x02]; // Command: 0x1000 (PortConnect), Length partial
        let header_part2 = [0x00, 0x00, 0x00]; // Length: 2 bytes
        let payload = [0xCA, 0xFE];

        let mut mock = Builder::new()
            .read(&header_part1)
            .wait(Duration::from_millis(10)) // Simulate network lag
            .read(&header_part2)
            .read(&payload)
            .build();

        let mut reader = AmsReader::new(&mut mock);
        let frame = reader
            .read_frame()
            .await
            .expect("Should assemble fragmented frame");

        assert_eq!(frame.header().command(), AmsCommand::PortConnect);
        assert_eq!(frame.payload(), &payload);
    }

    #[tokio::test]
    async fn test_clean_eof() {
        let mut mock = Builder::new().build(); // Empty stream
        let mut reader = AmsReader::new(&mut mock);

        let err = reader.read_frame().await.unwrap_err();

        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[tokio::test]
    async fn test_dirty_eof_in_header() {
        // Scenario: Connection drops while reading header.
        let partial_header = [0x00, 0x10]; // Only 2 bytes
        let mut mock = Builder::new().read(&partial_header).build();
        let mut reader = AmsReader::new(&mut mock);

        let err = reader.read_frame().await.unwrap_err();

        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[tokio::test]
    async fn test_payload_too_large() {
        let mut header = [0u8; AmsTcpHeader::LENGTH];
        let bad_len = (AMS_FRAME_MAX_LEN as u32 + 1).to_le_bytes();
        header[2..6].copy_from_slice(&bad_len);

        let mut mock = Builder::new().read(&header).build();
        let mut reader = AmsReader::new(&mut mock);

        let err = reader.read_frame().await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("Payload too large"));
    }

    #[tokio::test]
    async fn stream_yields_frames_then_ends() {
        let data1 = AmsFrame::new(AmsCommand::AdsCommand, [0x01]).to_vec();
        let data2 = AmsFrame::new(AmsCommand::PortConnect, [0x02, 0x03]).to_vec();

        let mock = Builder::new().read(&data1).read(&data2).build();

        let mut reader = AmsReader::new(mock);

        let f1 = reader.next().await.unwrap().unwrap();
        assert_eq!(f1.payload(), &[0x01]);

        let f2 = reader.next().await.unwrap().unwrap();
        assert_eq!(f2.payload(), &[0x02, 0x03]);

        assert!(reader.next().await.is_none());
    }
}
