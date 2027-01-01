use std::io;
use std::sync::mpsc::{RecvError, RecvTimeoutError, SendError};
use std::sync::{Arc, PoisonError};
use tcads_core::ads::{AdsSymbolInfoError, AdsTypeInfoError};
use tcads_core::ams::{AddrError, NetIdError};
use tcads_core::{AdsError, AdsReturnCode, AmsError, ProtocolError};
#[cfg(feature = "tokio")]
use tokio::sync::mpsc::error::SendError as TokioSendError;

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] Arc<io::Error>),
    #[error(transparent)]
    AdsError(#[from] AdsError),
    #[error(transparent)]
    AmsError(#[from] AmsError),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error(transparent)]
    AdsReturnCode(#[from] AdsReturnCode),
    #[error(transparent)]
    NetIdError(#[from] NetIdError),
    #[error(transparent)]
    AmsAddrError(#[from] AddrError),
    #[error(transparent)]
    AdsTypeInfoError(#[from] AdsTypeInfoError),
    #[error(transparent)]
    AdsSymbolInfoError(#[from] AdsSymbolInfoError),
    #[error("Disconnected")]
    Disconnected,
    /// No answer came in time.
    ///
    /// A request that was not sent yet is not sent any more. If it was already sent, the target may
    /// still carry it out, because ADS cannot cancel a request. So after a write or a method call
    /// timed out, you don't know if it happened. Read the value back, or only repeat it if doing it
    /// twice is safe.
    #[error("Timed out")]
    Timeout,
    #[error("Poisoned lock")]
    PoisonedLock,
    #[error("Invalid payload")]
    InvalidPayload,
    /// A request, or the answer it asks for, does not fit in one message. Nothing was sent.
    #[error("Too much data for one request: {size} bytes (max {max})")]
    TooLarge { size: u64, max: u64 },
    #[error(transparent)]
    Serde(#[from] tcads_serde::Error),
    #[error("Handle for symbol '{0}' is no longer valid")]
    HandleInvalidated(Arc<str>),
    #[error("method '{method_name}' not found on type '{type_name}'")]
    MethodNotFound {
        type_name: Arc<str>,
        method_name: Arc<str>,
    },
    #[error("method '{method_name}' exists but is not callable over ADS")]
    MethodNotCallable { method_name: Arc<str> },
    /// Nothing was sent. The PLC would use the values as an address, which can crash its program.
    ///
    /// TwinCAT does this for a `POINTER TO ARRAY`, a `REFERENCE TO ARRAY` and an array in `VAR_IN_OUT`. Give
    /// the array type a name in the PLC code, such as `TYPE T_Row : ARRAY[0..2] OF DINT; END_TYPE`, and use
    /// `T_Row` instead, for example `POINTER TO T_Row`.
    #[error("the PLC wants an address for '{parameter}' ({type_name}), not a list of values")]
    AddressExpected {
        parameter: Arc<str>,
        type_name: Arc<str>,
    },
    #[error("registry key '{key}' not found")]
    RegistryKeyNotFound { key: Arc<str> },
    /// The target also answers like this if the value is larger than 64 KiB.
    #[error("registry value '{name}' not found in key '{key}'")]
    RegistryValueNotFound { key: Arc<str>, name: Arc<str> },
    #[error("program '{path}' not found")]
    ProgramNotFound { path: Arc<str> },
}

pub type Result<T> = std::result::Result<T, Error>;

impl<T> From<PoisonError<T>> for Error {
    fn from(_: PoisonError<T>) -> Self {
        Error::PoisonedLock
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Error::Io(Arc::new(err))
    }
}

impl<T> From<SendError<T>> for Error {
    fn from(_: SendError<T>) -> Self {
        Error::Disconnected
    }
}

impl From<RecvError> for Error {
    fn from(_: RecvError) -> Self {
        Error::Disconnected
    }
}

impl From<RecvTimeoutError> for Error {
    fn from(err: RecvTimeoutError) -> Self {
        match err {
            RecvTimeoutError::Timeout => Error::Timeout,
            RecvTimeoutError::Disconnected => Error::Disconnected,
        }
    }
}

#[cfg(feature = "tokio")]
impl<T> From<TokioSendError<T>> for Error {
    fn from(_: TokioSendError<T>) -> Self {
        Error::Disconnected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn io_error_converts_and_clones() {
        let err = Error::from(io::Error::new(io::ErrorKind::ConnectionRefused, "refused"));
        let cloned = err.clone();
        assert!(matches!(cloned, Error::Io(_)));
        assert!(err.to_string().contains("refused"));
    }

    #[test]
    fn poison_error_converts() {
        let mutex = Mutex::new(0u32);
        let _ = std::panic::catch_unwind(|| {
            let _guard = mutex.lock().unwrap();
            panic!("poison the lock");
        });
        let err = Error::from(mutex.lock().unwrap_err());
        assert!(matches!(err, Error::PoisonedLock));
    }

    #[test]
    fn a_timeout_is_not_a_lost_connection() {
        assert!(matches!(
            Error::from(RecvTimeoutError::Timeout),
            Error::Timeout
        ));
        assert!(matches!(
            Error::from(RecvTimeoutError::Disconnected),
            Error::Disconnected
        ));
        assert!(matches!(Error::from(RecvError), Error::Disconnected));
        assert!(matches!(Error::from(SendError(1)), Error::Disconnected));
    }
}
