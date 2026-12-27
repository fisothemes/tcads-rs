use super::{FromRequest, Responder};
use crate::tasks::blocking::{Notifier, Registry};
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
        let handle = self.registry.subscribe(self.id)?;
        Ok(Notifier::new(
            handle,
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
