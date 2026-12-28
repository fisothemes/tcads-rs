use super::Responder;
use tcads_core::{AdsReturnCode, SumWriteResponse};

impl Responder<SumWriteResponse> {
    /// Answers with one result per item, in the order of the items: `Ok(())` if it was written,
    /// or an error code for that item alone.
    ///
    /// # Errors
    ///
    /// - [`Error::SumResultCount`](crate::Error::SumResultCount) if there are more or fewer
    ///   results than items. The client gets `AdsErrDeviceAborted`.
    /// - [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok(
        mut self,
        results: impl IntoIterator<Item = Result<(), AdsReturnCode>>,
    ) -> crate::Result<()> {
        let answer = self
            .sum_results(results)?
            .into_iter()
            .flat_map(|result| result.err().unwrap_or(AdsReturnCode::Ok).to_bytes())
            .collect();
        self.send_sum(answer)
    }
}
