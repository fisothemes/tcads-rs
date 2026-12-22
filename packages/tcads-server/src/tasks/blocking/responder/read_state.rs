use super::{FromRequest, Responder};
use crate::tasks::blocking::Registry;
use tcads_core::protocol::{AdsReadStateRequest, AdsReadStateResponse};
use tcads_core::{AdsReturnCode, AdsState, DeviceState};

impl Responder<AdsReadStateResponse> {
    /// Answers with this device's ADS state and device state.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(mut self, ads_state: AdsState, device_state: DeviceState) -> crate::Result<()> {
        let frame = AdsReadStateResponse::new(
            self.target,
            self.source,
            self.invoke_id,
            AdsReturnCode::Ok,
            ads_state,
            device_state,
        )
        .into_frame();
        self.send(frame)
    }
}

impl FromRequest<AdsReadStateRequest> for Responder<AdsReadStateResponse> {
    fn from_request(req: &AdsReadStateRequest, registry: Registry) -> Self {
        Self::from_request_header(req.header(), registry)
    }
}
