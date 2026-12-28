//! A frame that is still being read, shared by the async readers.

use std::io::{Error, ErrorKind, Result};
use tcads_core::{AMS_FRAME_MAX_LEN, AmsFrame, AmsTcpHeader};

/// Collects the bytes of one frame, however many reads they arrive in.
///
/// The async readers own one of these instead of keeping the bytes in a future. A future can be
/// dropped halfway through a frame, by `select!`, by a timeout, or between two polls of a
/// `Stream`. The bytes it had already read would be lost with it, and every frame after them
/// would be read from the wrong place.
#[derive(Debug, Default)]
pub(crate) struct PartialFrame {
    header: [u8; AmsTcpHeader::LENGTH],
    /// `Some` once the header is complete.
    payload: Option<(AmsTcpHeader, Vec<u8>)>,
    /// How much of the current part, header or payload, has been read.
    filled: usize,
}

impl PartialFrame {
    /// The space for the next bytes to read. Never empty.
    pub fn unfilled(&mut self) -> &mut [u8] {
        match &mut self.payload {
            Some((_, payload)) => &mut payload[self.filled..],
            None => &mut self.header[self.filled..],
        }
    }

    /// Records that `n` bytes were read into [`unfilled`](Self::unfilled), and returns the frame
    /// if that completed it. The next frame starts empty.
    ///
    /// # Errors
    ///
    /// - [`ErrorKind::UnexpectedEof`] if `n` is `0`, because the stream has ended.
    /// - [`ErrorKind::InvalidData`] if the header asks for more than [`AMS_FRAME_MAX_LEN`].
    pub fn advance(&mut self, n: usize) -> Result<Option<AmsFrame>> {
        if n == 0 {
            return Err(Error::from(ErrorKind::UnexpectedEof));
        }

        self.filled += n;
        if !self.unfilled().is_empty() {
            return Ok(None);
        }
        self.filled = 0;

        if let Some((header, payload)) = self.payload.take() {
            return Ok(Some(AmsFrame::from_parts(header, payload)));
        }

        let header = AmsTcpHeader::from(self.header);
        match header.length() as usize {
            0 => Ok(Some(AmsFrame::from_parts(header, Vec::new()))),
            len if len > AMS_FRAME_MAX_LEN => Err(Error::new(
                ErrorKind::InvalidData,
                format!("Payload too large: {len} bytes (max {AMS_FRAME_MAX_LEN})"),
            )),
            len => {
                self.payload = Some((header, vec![0; len]));
                Ok(None)
            }
        }
    }
}
