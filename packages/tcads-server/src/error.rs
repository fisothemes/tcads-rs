//! The error type for `tcads-server`.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{RecvError, RecvTimeoutError, SendError};
use tcads_core::ams::{AddrError, NetIdError};
use tcads_core::{AdsError, AdsReturnCode, AmsAddr, AmsError, AmsPort, ProtocolError};

/// Errors returned by `tcads-server`.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// An I/O error on the connection. Wrapped in an [`Arc`] so the error stays [`Clone`].
    #[error("I/O error: {0}")]
    Io(#[from] Arc<io::Error>),
    /// An ADS-level error from `tcads-core`.
    #[error(transparent)]
    AdsError(#[from] AdsError),
    /// An AMS-level error from `tcads-core`.
    #[error(transparent)]
    AmsError(#[from] AmsError),
    /// A frame could not be built or parsed, for example a device name too long for a
    /// Read Device Info response.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// An ADS return code that signals an error.
    #[error(transparent)]
    AdsReturnCode(#[from] AdsReturnCode),
    /// An invalid AMS Net ID.
    #[error(transparent)]
    NetIdError(#[from] NetIdError),
    /// An invalid AMS address.
    #[error(transparent)]
    AmsAddrError(#[from] AddrError),
    /// The router closed the connection instead of answering `PortConnect`. This usually
    /// means the port is already in use.
    #[error(
        "AMS router closed the connection during PortConnect for port {port} \
        (the port is probably in use)"
    )]
    PortConnectClosed { port: AmsPort },
    /// The router did not answer `PortConnect` within the timeout.
    #[error("AMS router did not answer PortConnect for port {port} in time")]
    PortConnectTimeout { port: AmsPort },
    /// The router assigned a different port than the one asked for.
    #[error("requested port {requested}, but the AMS router assigned {assigned}")]
    PortMismatch {
        requested: AmsPort,
        assigned: AmsAddr,
    },
    /// The source address given to `bind_remote` has port `0`, which no client can address.
    #[error("invalid source address {0}: the port must not be {port}", port = .0.port())]
    InvalidSource(AmsAddr),
    /// The connection has ended: the reader or writer is gone.
    #[error("Disconnected")]
    Disconnected,
    /// The subscription has ended, but the connection has not: the client unsubscribed or is
    /// gone.
    #[error("the notification subscription is closed")]
    NotificationClosed,
    /// A notification without data. A client would read it as the end of the subscription.
    #[error("a notification must carry data")]
    EmptyNotification,
    /// The answer to a sum command had more or fewer results than the request had items.
    #[error("sum command has {expected} items, but got {got} results")]
    SumResultCount { expected: usize, got: usize },
    /// The router passed to [`serve`](crate::routing::serve) has a mistake in it.
    #[cfg(feature = "routing")]
    #[error(transparent)]
    Setup(#[from] crate::routing::SetupError),
    /// No request arrived within the timeout given to `recv_timeout`.
    #[error("Timed out")]
    Timeout,
}

/// A [`Result`](std::result::Result) with [`Error`] as the error type.
pub type Result<T> = std::result::Result<T, Error>;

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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn io_errors_keep_their_kind() {
        let error = Error::from(io::Error::from(io::ErrorKind::ConnectionReset));
        assert!(matches!(error, Error::Io(e) if e.kind() == io::ErrorKind::ConnectionReset));
    }

    #[test]
    fn a_refused_port_is_named() {
        let port = AmsPort::new(26777);
        let error = Error::PortConnectClosed { port }.to_string();
        assert!(
            error.contains("26777") && error.contains("in use"),
            "{error}"
        );
    }
}
