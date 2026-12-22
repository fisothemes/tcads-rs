use super::{FromRequest, Responder};
use crate::tasks::blocking::Registry;
use tcads_core::AdsReturnCode;
use tcads_core::protocol::{AdsReadWriteRequest, AdsReadWriteResponseOwned};

impl Responder<AdsReadWriteResponseOwned> {
    /// Answers with `data`.
    ///
    /// As with Read, the read length the client asked for comes with the request, and how many
    /// bytes you send is up to your server.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(mut self, data: impl Into<Vec<u8>>) -> crate::Result<()> {
        let frame = AdsReadWriteResponseOwned::new(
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

impl FromRequest<AdsReadWriteRequest<'_>> for Responder<AdsReadWriteResponseOwned> {
    fn from_request(req: &AdsReadWriteRequest<'_>, registry: Registry) -> Self {
        Self::from_request_header(req.header(), registry)
    }
}
