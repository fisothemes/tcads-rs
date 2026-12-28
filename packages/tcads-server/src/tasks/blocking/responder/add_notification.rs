use super::{FromRequest, Responder};
use crate::tasks::blocking::{Notifier, Registry};
use tcads_core::AdsReturnCode;
use tcads_core::protocol::{AdsAddDeviceNotificationRequest, AdsAddDeviceNotificationResponse};

impl Responder<AdsAddDeviceNotificationResponse> {
    /// Accepts the subscription and returns the [`Notifier`] that sends its samples.
    ///
    /// The answer is queued before this returns, so the client always learns its handle before
    /// the first sample arrives. Dropping the notifier ends the subscription.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(mut self) -> crate::Result<Notifier> {
        self.answered = true;
        let handles = self.registry.subscribe(self.id, 1, |handles| {
            AdsAddDeviceNotificationResponse::new(
                self.target,
                self.source,
                self.invoke_id,
                AdsReturnCode::Ok,
                handles[0],
            )
            .into_frame()
        })?;
        Ok(Notifier::new(
            handles[0],
            self.target,
            self.source,
            self.registry.clone(),
        ))
    }
}

impl FromRequest<AdsAddDeviceNotificationRequest> for Responder<AdsAddDeviceNotificationResponse> {
    fn from_request(req: &AdsAddDeviceNotificationRequest, registry: Registry) -> Self {
        Self::from_request_header(req.header(), registry)
    }
}
