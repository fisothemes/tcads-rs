use super::{FromRequest, Responder};
use crate::tasks::Registry;
use tcads_core::protocol::{AdsReadDeviceInfoRequest, AdsReadDeviceInfoResponse};
use tcads_core::{AdsDeviceVersion, AdsReturnCode};

impl Responder<AdsReadDeviceInfoResponse> {
    /// Answers with this device's version and name.
    ///
    /// # Errors
    ///
    /// - An error if `name` does not fit the ADS device name field. The client gets
    ///   `AdsErrDeviceAborted`.
    /// - [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(
        mut self,
        version: impl Into<AdsDeviceVersion>,
        name: impl AsRef<str>,
    ) -> crate::Result<()> {
        let frame = AdsReadDeviceInfoResponse::try_new(
            self.target,
            self.source,
            self.invoke_id,
            AdsReturnCode::Ok,
            version.into(),
            name,
        )
        .inspect_err(|_| self.abort())?
        .into_frame();
        self.send(frame)
    }
}

impl FromRequest<AdsReadDeviceInfoRequest> for Responder<AdsReadDeviceInfoResponse> {
    fn from_request(req: &AdsReadDeviceInfoRequest, registry: Registry) -> Self {
        Self::from_request_header(req.header(), registry)
    }
}
