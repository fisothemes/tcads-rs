use super::Responder;
use crate::tasks::blocking::Notifier;
use tcads_core::protocol::AdsReadWriteResponseOwned;
use tcads_core::{AdsNotificationHandle, AdsReturnCode, SumAddNotificationResponse};

impl Responder<SumAddNotificationResponse> {
    /// Answers with one result per item, in the order of the items: `Ok(())` to accept the
    /// subscription, or an error code for that item alone.
    ///
    /// Returns a [`Notifier`] for each accepted item and the error code for each refused one, in
    /// the same order. The answer is queued before this returns, so the client always learns its
    /// handles before the first sample arrives.
    ///
    /// # Errors
    ///
    /// - [`Error::SumResultCount`](crate::Error::SumResultCount) if there are more or fewer
    ///   results than items. The client gets `AdsErrDeviceAborted`.
    /// - [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(
        mut self,
        results: impl IntoIterator<Item = Result<(), AdsReturnCode>>,
    ) -> crate::Result<Vec<Result<Notifier, AdsReturnCode>>> {
        let results = self.sum_results(results)?;
        let accepted = results.iter().filter(|result| result.is_ok()).count();

        let (target, source, invoke_id) = (self.target, self.source, self.invoke_id);
        self.answered = true;
        let handles = self.registry.subscribe(self.id, accepted, |handles| {
            let mut handles = handles.iter();
            let mut answer = Vec::with_capacity(results.len() * 8);
            for result in &results {
                let (code, handle) = match result {
                    Ok(()) => (AdsReturnCode::Ok, handles.next().copied()),
                    Err(code) => (*code, None),
                };
                let handle = handle.unwrap_or(AdsNotificationHandle::new(0));
                answer.extend_from_slice(&code.to_bytes());
                answer.extend_from_slice(&handle.to_bytes());
            }
            AdsReadWriteResponseOwned::new(target, source, invoke_id, AdsReturnCode::Ok, answer)
                .into_frame()
        })?;

        // There is exactly one handle per accepted item.
        let mut notifiers = handles
            .into_iter()
            .map(|handle| Notifier::new(handle, target, source, self.registry.clone()));
        Ok(results
            .into_iter()
            .filter_map(|result| match result {
                Ok(()) => notifiers.next().map(Ok),
                Err(code) => Some(Err(code)),
            })
            .collect())
    }
}
