//! What the responders of all sum commands share.

use super::Responder;
use crate::tasks::Registry;
use tcads_core::AdsReturnCode;
use tcads_core::protocol::{AdsReadWriteRequest, AdsReadWriteResponseOwned};

/// What the answer to a sum command has to look like. Empty for every other command.
#[derive(Debug, Default)]
pub(crate) struct SumLayout {
    /// One per item. The requested length for a sum read, otherwise unused.
    lengths: Vec<u32>,
    form: SumReadForm,
}

/// The three forms of a sum read answer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum SumReadForm {
    /// Results only, so the client finds each item's data by the length it asked for.
    #[default]
    Fixed,
    /// Results and lengths, where every item still takes up the length asked for.
    FixedWithLengths,
    /// Results and lengths, where every item is as long as its data.
    Actual,
}

impl SumLayout {
    pub(crate) fn fixed(lengths: Vec<u32>) -> Self {
        Self {
            lengths,
            form: SumReadForm::Fixed,
        }
    }

    pub(crate) fn fixed_with_lengths(lengths: Vec<u32>) -> Self {
        Self {
            lengths,
            form: SumReadForm::FixedWithLengths,
        }
    }

    pub(crate) fn actual(lengths: Vec<u32>) -> Self {
        Self {
            lengths,
            form: SumReadForm::Actual,
        }
    }

    /// The layout of an answer that only depends on the number of items.
    pub(crate) fn count(count: usize) -> Self {
        Self::fixed(vec![0; count])
    }

    /// The size of an answer that takes up the requested lengths, whatever the server sends.
    /// `0` if the size depends on the server's data.
    pub(crate) fn fixed_size(&self) -> u64 {
        match self.form {
            SumReadForm::Actual => 0,
            _ => self.lengths.iter().map(|len| 8 + u64::from(*len)).sum(),
        }
    }

    pub(super) fn lengths(&self) -> &[u32] {
        &self.lengths
    }

    pub(super) fn form(&self) -> SumReadForm {
        self.form
    }
}

impl<T> Responder<T> {
    /// Creates the responder for a sum command, which arrives as a ReadWrite request.
    pub(crate) fn from_sum(
        req: &AdsReadWriteRequest<'_>,
        registry: Registry,
        sum: SumLayout,
    ) -> Self {
        let mut responder = Self::from_request_header(req.header(), registry);
        responder.sum = sum;
        responder
    }

    /// Collects one result per item. `Err(Ok)` is not an error, so it becomes
    /// `AdsErrDeviceError`, as in [`err`](Self::err). Aborts the request if there are more or fewer
    /// results than items.
    pub(super) fn sum_results<R>(
        &mut self,
        results: impl IntoIterator<Item = Result<R, AdsReturnCode>>,
    ) -> crate::Result<Vec<Result<R, AdsReturnCode>>> {
        let results: Vec<_> = results
            .into_iter()
            .map(|result| {
                result.map_err(|code| match code {
                    AdsReturnCode::Ok => AdsReturnCode::AdsErrDeviceError,
                    code => code,
                })
            })
            .collect();

        let expected = self.sum.lengths().len();
        if results.len() != expected {
            self.abort();
            return Err(crate::Error::SumResultCount {
                expected,
                got: results.len(),
            });
        }
        Ok(results)
    }

    /// Sends `data` as the answer to a sum command.
    pub(super) fn send_sum(&mut self, data: Vec<u8>) -> crate::Result<()> {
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

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use crate::Error;
    use crate::tasks::AdsRequest;
    use crate::tasks::test_util::{Connection, client, header, samples, sum};
    use tcads_core::protocol::AdsReadWriteResponse;
    use tcads_core::{
        AdsNotificationAttrib, AdsReturnCode, AdsTransMode, IndexGroup, SumReadRequest,
    };

    const REFUSED: AdsReturnCode = AdsReturnCode::AdsErrDeviceInvalidOffset;

    /// Reads three items of 4 bytes. The first has too little data, the second is refused, and the
    /// third has too much. Returns the data of the answer.
    fn answer(group: IndexGroup) -> Vec<u8> {
        let connection = Connection::new();
        let item = SumReadRequest::new(1.into(), 2.into(), 4).to_bytes();
        match connection.request(&sum(group, 3, &item.repeat(3))) {
            AdsRequest::SumRead { items, responder } => {
                assert_eq!(items.len(), 3);
                let results = [Ok(vec![1, 2]), Err(REFUSED), Ok(vec![1, 2, 3, 4, 5])];
                responder.ok(results).unwrap();
            }
            request => panic!("unexpected {request:?}"),
        }
        let frame = connection.answer();
        let response = AdsReadWriteResponse::try_from(&frame).unwrap();
        assert_eq!(response.result(), AdsReturnCode::Ok);
        response.data().to_vec()
    }

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    /// The client finds each item by the length it asked for.
    #[test]
    fn sum_read_fills_up_and_cuts_off_the_data() {
        let refused = u32::from_le_bytes(REFUSED.to_bytes());
        let data = [1, 2, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4];
        assert_eq!(
            answer(IndexGroup::SUM_READ),
            [&words(&[0, refused, 0])[..], &data].concat()
        );
        assert_eq!(
            answer(IndexGroup::SUM_READ_EX),
            [&words(&[0, 4, refused, 4, 0, 4])[..], &data].concat()
        );
    }

    #[test]
    fn sum_read_ex2_sends_the_data_as_it_is() {
        let refused = u32::from_le_bytes(REFUSED.to_bytes());
        assert_eq!(
            answer(IndexGroup::SUM_READ_EX2),
            [
                &words(&[0, 2, refused, 0, 0, 5])[..],
                &[1, 2, 1, 2, 3, 4, 5]
            ]
            .concat()
        );
    }

    #[test]
    fn each_item_needs_a_result() {
        let connection = Connection::new();
        let item = SumReadRequest::new(1.into(), 2.into(), 0).to_bytes();
        match connection.request(&sum(IndexGroup::SUM_WRITE, 2, &item.repeat(2))) {
            AdsRequest::SumWrite { responder, .. } => assert!(matches!(
                responder.ok([Ok(())]),
                Err(Error::SumResultCount {
                    expected: 2,
                    got: 1
                })
            )),
            request => panic!("unexpected {request:?}"),
        }
        connection.assert_refused(client(1), 1, AdsReturnCode::AdsErrDeviceAborted);
    }

    #[test]
    fn ok_is_not_an_error_for_an_item() {
        let connection = Connection::new();
        let item = SumReadRequest::new(1.into(), 2.into(), 0).to_bytes();
        match connection.request(&sum(IndexGroup::SUM_WRITE, 1, &item)) {
            AdsRequest::SumWrite { responder, .. } => {
                responder.ok([Err(AdsReturnCode::Ok)]).unwrap();
            }
            request => panic!("unexpected {request:?}"),
        }
        let frame = connection.answer();
        let response = AdsReadWriteResponse::try_from(&frame).unwrap();
        assert_eq!(response.data(), AdsReturnCode::AdsErrDeviceError.to_bytes());
    }

    #[test]
    fn each_accepted_subscription_gets_a_notifier() {
        let connection = Connection::new();
        let cycle = std::time::Duration::ZERO;
        let attributes = AdsNotificationAttrib::new(4, AdsTransMode::ServerOnChange, cycle, cycle);
        let item = [
            &1u32.to_le_bytes()[..],
            &2u32.to_le_bytes(),
            &attributes.to_bytes(),
        ]
        .concat();
        let item = [item, vec![0; 16]].concat();
        let item = &item[..tcads_core::SumAddNotificationRequest::LENGTH];
        let notifiers =
            match connection.request(&sum(IndexGroup::SUM_ADD_NOTIFICATION, 3, &item.repeat(3))) {
                AdsRequest::SumAddNotification { responder, .. } => {
                    responder.ok([Ok(()), Err(REFUSED), Ok(())]).unwrap()
                }
                request => panic!("unexpected {request:?}"),
            };

        let refused = u32::from_le_bytes(REFUSED.to_bytes());
        let frame = connection.answer();
        assert_eq!(header(&frame).error_code(), AdsReturnCode::Ok);
        let response = AdsReadWriteResponse::try_from(&frame).unwrap();
        assert_eq!(response.data(), words(&[0, 1, refused, 0, 0, 2]));

        assert!(matches!(notifiers[1], Err(REFUSED)));
        notifiers[2].as_ref().unwrap().notify([9]).unwrap();
        let expected = (client(1), vec![(2, vec![9])]);
        assert_eq!(samples(&connection.answer()), expected);
    }
}
