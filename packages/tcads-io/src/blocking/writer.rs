use super::traits::WriteAllVectored;
use std::borrow::Borrow;
use std::io::{self, BufWriter, IntoInnerError, IoSlice, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;
use tcads_core::AmsFrame;

/// A buffered writer specialised for serializing AMS frames to a byte stream.
///
/// This struct wraps an underlying writer in a [`BufWriter`].
///
/// # Latency Note
///
/// To ensure real-time responsiveness for ADS commands, [`write_frame`](Self::write_frame)
/// **automatically flushes** the buffer after writing each frame.
///
/// This prevents commands from sitting in the buffer waiting for 8KB of data to accumulate.
pub struct AmsWriter<W: Write = TcpStream> {
    writer: BufWriter<W>,
}

impl<W: Write> AmsWriter<W> {
    /// Creates a new AmsWriter with [default buffering](BufWriter::new).
    pub fn new(writer: W) -> Self {
        Self {
            writer: BufWriter::new(writer),
        }
    }

    /// Creates a new AmsWriter with a specific buffer capacity.
    pub fn with_capacity(writer: W, capacity: usize) -> Self {
        Self {
            writer: BufWriter::with_capacity(capacity, writer),
        }
    }

    /// Writes a frame and immediately flushes the buffer.
    ///
    /// This method performs the following steps:
    /// 1. Queues the header and payload into the internal buffer using vectored writes.
    /// 2. Calls [`flush`](Write::flush) to send the packet immediately.
    pub fn write_frame(&mut self, frame: &AmsFrame) -> io::Result<()> {
        self.queue_frame(frame)?;
        self.flush()
    }

    /// Writes several frames and sends them together, which takes fewer system calls than
    /// [`write_frame`](Self::write_frame) for each.
    ///
    /// Takes frames or references to them. When the buffer is full, the frames in it are sent
    /// early.
    pub fn write_frames<I>(&mut self, frames: I) -> io::Result<()>
    where
        I: IntoIterator<Item: Borrow<AmsFrame>>,
    {
        for frame in frames {
            self.queue_frame(frame.borrow())?;
        }
        self.flush()
    }

    /// Puts a frame in the buffer without sending it.
    ///
    /// Use this to send several frames together: queue each one, then call
    /// [`flush`](Self::flush). When the buffer is full, the frames in it are sent early.
    pub fn queue_frame(&mut self, frame: &AmsFrame) -> io::Result<()> {
        let header_bytes = frame.header().to_bytes();
        let mut bufs = [IoSlice::new(&header_bytes), IoSlice::new(frame.payload())];

        WriteAllVectored::write_all_vectored(&mut self.writer, &mut bufs)
    }

    /// Sends the frames that are still in the buffer.
    pub fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }

    /// Consumes the AmsWriter, returning the writer
    ///
    /// # Note
    ///
    /// The buffer is written out (flushed) before returning the writer.
    pub fn into_inner(self) -> Result<W, IntoInnerError<BufWriter<W>>> {
        self.writer.into_inner()
    }

    /// Returns a reference to the underlying writer.
    pub fn get_ref(&self) -> &W {
        self.writer.get_ref()
    }

    /// Returns a mutable reference to the underlying writer.
    ///
    /// # Note
    ///
    /// It is inadvisable to directly write to the underlying writer.
    pub fn get_mut(&mut self) -> &mut W {
        self.writer.get_mut()
    }
}

impl AmsWriter<TcpStream> {
    /// Set write timeout for [`TcpStream`].
    ///
    /// If the value specified is [`None`], then read calls will block indefinitely.
    /// An [`Err`] is returned if the zero [`Duration`] is passed to this method.
    pub fn set_write_timeout(&mut self, dur: impl Into<Option<Duration>>) -> io::Result<()> {
        self.writer.get_mut().set_write_timeout(dur.into())
    }

    /// Returns the write timeout of the underlying stream.
    ///
    /// If the timeout is [`None`], then [`write_frame`](Self::write_frame) calls will block indefinitely
    pub fn timeout(&self) -> io::Result<Option<Duration>> {
        self.writer.get_ref().write_timeout()
    }

    /// Returns the socket address of the remote peer of this TCP connection.
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.writer.get_ref().peer_addr()
    }

    /// Returns the socket address of the local half of this TCP connection
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.writer.get_ref().local_addr()
    }

    /// Shuts down the read, write, or both halves of this connection.
    /// This function will cause all pending and future I/O on the specified
    /// portions to return immediately with an appropriate value
    /// (see documentation for [`Shutdown`]).
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.writer.get_ref().shutdown(how)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::AmsCommand;

    #[test]
    fn test_write_frame_flushes_correctly() {
        let frame = AmsFrame::new(AmsCommand::PortConnect, [0xCA, 0xFE]);

        let mut buffer = Vec::new();
        let mut writer = AmsWriter::new(&mut buffer);

        writer.write_frame(&frame).expect("Write should succeed");

        let expected = [
            0x00, 0x10, // Command: Port Connect (0x1000)
            0x02, 0x00, 0x00, 0x00, // Length: 2 bytes
            0xCA, 0xFE, // Payload: CA FE
        ];

        let buffer = writer.into_inner().expect("Should return borrowed buffer");

        assert_eq!(
            buffer, &expected,
            "Buffer should contain flushed frame data"
        );
    }
}
