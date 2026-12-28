use crate::partial_frame::PartialFrame;
use futures::io::{self, AsyncRead, BufReader};
use futures::stream::Stream;
use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tcads_core::AmsFrame;

/// A buffered reader specialised for parsing AMS frames from an asynchronous byte stream.
///
/// This struct wraps an underlying async reader in a [`BufReader`] to minimise system calls
/// when reading the 6-byte [AMS/TCP header](tcads_core::AmsTcpHeader) and the variable-length payload.
pub struct AmsReader<R: AsyncRead + Unpin> {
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
    /// Steps:
    /// 1. Detect clean EOF (returns `UnexpectedEof`).
    /// 2. Read the 6-byte AMS/TCP header.
    /// 3. Validate payload length against [`AMS_FRAME_MAX_LEN`](tcads_core::AMS_FRAME_MAX_LEN).
    /// 4. Read the exact payload.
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
            let buf = self.partial.unfilled();
            let n = ready!(Pin::new(&mut self.reader).poll_read(cx, buf))?;
            if let Some(frame) = self.partial.advance(n)? {
                return Poll::Ready(Ok(frame));
            }
        }
    }

    /// Consumes the reader, returning the underlying stream.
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
    use futures::executor::block_on;
    use futures::io::Cursor;
    use tcads_core::{AMS_FRAME_MAX_LEN, AmsCommand, AmsTcpHeader};

    #[test]
    fn read_frame_reads_one_frame() {
        let data = AmsFrame::new(AmsCommand::PortConnect, [0x01, 0x02]).to_vec();
        let mut reader = AmsReader::new(Cursor::new(data));

        let frame = block_on(reader.read_frame()).expect("Should read valid frame");

        assert_eq!(frame.header().command(), AmsCommand::PortConnect);
        assert_eq!(frame.header().length(), 2);
        assert_eq!(frame.payload(), &[0x01, 0x02]);
    }

    #[test]
    fn test_clean_eof() {
        let mut reader = AmsReader::new(Cursor::new(Vec::<u8>::new()));

        let err = block_on(reader.read_frame()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn test_dirty_eof_in_header() {
        // Only 2 bytes of a 6-byte header
        let partial = vec![0x00, 0x10];
        let mut reader = AmsReader::new(Cursor::new(partial));

        let err = block_on(reader.read_frame()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn test_payload_too_large() {
        let mut header = [0u8; AmsTcpHeader::LENGTH];
        let bad_len = (AMS_FRAME_MAX_LEN as u32 + 1).to_le_bytes();
        header[2..6].copy_from_slice(&bad_len);

        let mut reader = AmsReader::new(Cursor::new(header.to_vec()));

        let err = block_on(reader.read_frame()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("Payload too large"));
    }

    #[test]
    fn read_multiple_frames() {
        let mut data = Vec::new();
        data.extend_from_slice(&AmsFrame::new(AmsCommand::AdsCommand, [0xAA]).to_vec());
        data.extend_from_slice(&AmsFrame::new(AmsCommand::GetLocalNetId, [0xBB, 0xCC]).to_vec());

        let mut reader = AmsReader::new(Cursor::new(data));

        let f1 = block_on(reader.read_frame()).unwrap();
        assert_eq!(f1.header().command(), AmsCommand::AdsCommand);
        assert_eq!(f1.payload(), &[0xAA]);

        let f2 = block_on(reader.read_frame()).unwrap();
        assert_eq!(f2.header().command(), AmsCommand::GetLocalNetId);
        assert_eq!(f2.payload(), &[0xBB, 0xCC]);

        let err = block_on(reader.read_frame()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn stream_yields_frames_then_ends() {
        let mut data = Vec::new();
        data.extend_from_slice(&AmsFrame::new(AmsCommand::AdsCommand, [0x01]).to_vec());
        data.extend_from_slice(&AmsFrame::new(AmsCommand::PortConnect, [0x02, 0x03]).to_vec());

        let mut reader = AmsReader::new(Cursor::new(data));

        let f1 = block_on(reader.next()).unwrap().unwrap();
        assert_eq!(f1.payload(), &[0x01]);

        let f2 = block_on(reader.next()).unwrap().unwrap();
        assert_eq!(f2.payload(), &[0x02, 0x03]);

        assert!(block_on(reader.next()).is_none());
    }
}
