use super::{FromRequest, Responder};
use std::sync::mpsc::Sender;
use tcads_core::protocol::{AdsWriteRequest, AdsWriteResponse};
use tcads_core::{AdsReturnCode, AmsFrame};

impl Responder<AdsWriteResponse> {
    /// Answers that the data was written.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(mut self) -> crate::Result<()> {
        let frame =
            AdsWriteResponse::new(self.target, self.source, self.invoke_id, AdsReturnCode::Ok)
                .into_frame();
        self.send(frame)
    }
}

impl FromRequest<AdsWriteRequest<'_>> for Responder<AdsWriteResponse> {
    fn from_request(req: &AdsWriteRequest<'_>, write_tx: Sender<AmsFrame>) -> Self {
        Self::from_request_header(req.header(), write_tx)
    }
}
