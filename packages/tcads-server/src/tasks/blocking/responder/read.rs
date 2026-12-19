use super::{FromRequest, Responder};
use std::sync::mpsc::Sender;
use tcads_core::protocol::{AdsReadRequest, AdsReadResponseOwned};
use tcads_core::{AdsReturnCode, AmsFrame};

impl Responder<AdsReadResponseOwned> {
    /// Answers with `data`.
    ///
    /// The length the client asked for comes with the request. Whether you send that many
    /// bytes, fewer, or more is up to your server. Fewer is normal when the data is shorter
    /// than the client's buffer.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(mut self, data: impl Into<Vec<u8>>) -> crate::Result<()> {
        let frame = AdsReadResponseOwned::new(
            self.target,
            self.source,
            self.invoke_id,
            AdsReturnCode::Ok,
            data,
        )
        .into_frame();
        self.send(frame)
    }
}

impl FromRequest<AdsReadRequest> for Responder<AdsReadResponseOwned> {
    fn from_request(req: &AdsReadRequest, write_tx: Sender<AmsFrame>) -> Self {
        Self::from_request_header(req.header(), write_tx)
    }
}
