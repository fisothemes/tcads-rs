use super::Responder;
use super::sum::SumReadForm;
use tcads_core::{AdsReturnCode, SumReadResponseOwned};

impl Responder<SumReadResponseOwned> {
    /// Answers with one result per item, in the order of the items: its data, or an error code
    /// for that item alone.
    ///
    /// Two of the three sum read commands (`0xF080` and `0xF083`) give every item exactly the
    /// length the client asked for. For those, shorter data is filled up with zeros and longer
    /// data is cut off, because the client could not find the next item otherwise. With `0xF084`
    /// your data is sent as it is.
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
        let results = self.sum_results(results)?;
        let form = self.sum.form();

        let mut answer = Vec::new();
        let mut items = Vec::new();
        for (result, requested) in results.iter().zip(self.sum.lengths()) {
            let (code, data) = match result {
                Ok(data) => (AdsReturnCode::Ok, data.as_ref()),
                Err(code) => (*code, &[][..]),
            };

            let start = items.len();
            if form == SumReadForm::Actual {
                items.extend_from_slice(data);
            } else {
                let requested = *requested as usize;
                items.extend_from_slice(&data[..data.len().min(requested)]);
                items.resize(start + requested, 0);
            }

            answer.extend_from_slice(&code.to_bytes());
            if form != SumReadForm::Fixed {
                answer.extend_from_slice(&((items.len() - start) as u32).to_le_bytes());
            }
        }
        answer.append(&mut items);

        self.send_sum(answer)
    }
}
