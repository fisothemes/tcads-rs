use crate::ads::{AdsCommand, AdsError, AdsReturnCode};
use crate::ams::{AmsCommand, AmsError};

#[derive(Debug, Clone, thiserror::Error)]
pub enum ProtocolError {
    #[error("AMS Error: {0}")]
    Ams(#[from] AmsError),
    #[error("ADS Error: {0}")]
    Ads(#[from] AdsError),
    /// The ADS header of a response has an error, for example because the AMS router could not
    /// deliver the request. Some devices report their own errors there too.
    #[error("{0}")]
    HeaderError(AdsReturnCode),
    #[error("Unexpected AMS Command: expected {expected:?}, got {got:?}")]
    UnexpectedAmsCommand {
        expected: AmsCommand,
        got: AmsCommand,
    },
    #[error("Unexpected ADS Command: expected {expected:?}, got {got:?}")]
    UnexpectedAdsCommand {
        expected: AdsCommand,
        got: AdsCommand,
    },
    #[error("Unexpected Length: expected {expected}, got {got}")]
    UnexpectedLength { expected: usize, got: usize },
}
