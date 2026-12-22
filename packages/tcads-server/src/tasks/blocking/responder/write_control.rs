use super::{FromRequest, Responder};
use crate::tasks::blocking::Registry;
use tcads_core::AdsReturnCode;
use tcads_core::protocol::{AdsWriteControlRequest, AdsWriteControlResponse};

impl Responder<AdsWriteControlResponse> {
    /// Answers that the state change was accepted.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(mut self) -> crate::Result<()> {
        let frame = AdsWriteControlResponse::new(
            self.target,
            self.source,
            self.invoke_id,
            AdsReturnCode::Ok,
        )
        .into_frame();
        self.send(frame)
    }
}

impl FromRequest<AdsWriteControlRequest<'_>> for Responder<AdsWriteControlResponse> {
    fn from_request(req: &AdsWriteControlRequest<'_>, registry: Registry) -> Self {
        Self::from_request_header(req.header(), registry)
    }
}
