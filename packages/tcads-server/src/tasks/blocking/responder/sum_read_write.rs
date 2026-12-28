use super::Responder;
use tcads_core::{AdsReturnCode, SumReadWriteResponseOwned};

impl Responder<SumReadWriteResponseOwned> {
    /// Answers with one result per item, in the order of the items: the data to return, or an
    /// error code for that item alone.
    ///
    /// As with ReadWrite, how many bytes you send for an item is up to your server.
    ///
    /// # Errors
    ///
    /// - [`Error::SumResultCount`](crate::Error::SumResultCount) if there are more or fewer
    ///   results than items. The client gets `AdsErrDeviceAborted`.
    /// - [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn ok<D: AsRef<[u8]>>(
        mut self,
        results: impl IntoIterator<Item = Result<D, AdsReturnCode>>,
    ) -> crate::Result<()> {
        let mut answer = Vec::new();
        let mut items = Vec::new();
        for result in self.sum_results(results)? {
            let (code, len) = match result {
                Ok(data) => {
                    items.extend_from_slice(data.as_ref());
                    (AdsReturnCode::Ok, data.as_ref().len() as u32)
                }
                Err(code) => (code, 0),
            };
            answer.extend_from_slice(&code.to_bytes());
            answer.extend_from_slice(&len.to_le_bytes());
        }
        answer.append(&mut items);

        self.send_sum(answer)
    }
}
