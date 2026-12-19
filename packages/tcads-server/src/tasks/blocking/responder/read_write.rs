use super::{FromRequest, Responder};
use std::sync::mpsc::Sender;
use tcads_core::protocol::{AdsReadWriteRequest, AdsReadWriteResponseOwned};
use tcads_core::{AdsReturnCode, AmsFrame};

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
    fn from_request(req: &AdsReadWriteRequest<'_>, write_tx: Sender<AmsFrame>) -> Self {
        Self::from_request_header(req.header(), write_tx)
    }
}
