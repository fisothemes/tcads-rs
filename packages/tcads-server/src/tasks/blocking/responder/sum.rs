//! What the responders of all sum commands share.

use super::Responder;
use crate::tasks::blocking::Registry;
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
    /// `AdsErrDeviceError`, as in [`err`](Self::err).
    pub(super) fn sum_results<R>(
        &self,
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
