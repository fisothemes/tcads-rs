//! Responders answer ADS requests.
//!
//! [`Responder<T>`] is generic over the response type `T`. What every command shares (the
//! addresses, the invoke ID, error answers and the drop guard) lives on `impl<T> Responder<T>`.
//! Each response type adds its own `ok` in its own file.

use super::registry::{PendingRequest, Registry, RequestId};
use std::marker::PhantomData;
use tcads_core::{
    AdsCommand, AdsHeader, AdsReturnCode, AmsAddr, AmsCommand, AmsFrame, InvokeId, StateFlag,
};

mod add_notification;
mod read;
mod read_device_info;
mod read_state;
mod read_write;
mod sum;
mod sum_add_notification;
mod sum_read;
mod sum_read_write;
mod sum_write;
mod write;
mod write_control;

pub(crate) use sum::SumLayout;

/// Answers one ADS request.
///
/// A responder comes with each [`AdsRequest`](super::AdsRequest) and answers it exactly once:
/// with `ok`, which takes the response data for that command, or with [`err`](Self::err),
/// which takes an error code. Both consume the responder.
///
/// `T` is the response type, for example `Responder<AdsReadStateResponse>`. It decides which
/// `ok` is available, so answering a request with the wrong kind of data does not compile.
///
/// | Request                                                | `ok` takes                  |
/// |--------------------------------------------------------|-----------------------------|
/// | [`ReadDeviceInfo`](super::AdsRequest::ReadDeviceInfo)  | version and name            |
/// | [`Read`](super::AdsRequest::Read)                      | the data                    |
/// | [`Write`](super::AdsRequest::Write)                    | nothing                     |
/// | [`ReadWrite`](super::AdsRequest::ReadWrite)            | the data                    |
/// | [`ReadState`](super::AdsRequest::ReadState)            | ADS state and device state  |
/// | [`WriteControl`](super::AdsRequest::WriteControl)      | nothing                     |
/// | [`AddNotification`](super::AdsRequest::AddNotification) | nothing, returns a [`Notifier`](super::Notifier) |
/// | [`SumRead`](super::AdsRequest::SumRead) and the other sum commands | one result per item |
///
/// # Dropping
///
/// A responder that is dropped without an answer replies `AdsErrDeviceAborted`, so the client
/// is never left waiting for its timeout.
///
/// # Answering Later
///
/// A responder can be moved to another thread and answered there. If the server shuts down or
/// the connection ends first, the request is answered `AdsErrDeviceAborted` for you, and `ok`
/// and [`err`](Self::err) return [`Error::Disconnected`](crate::Error::Disconnected).
#[derive(Debug)]
pub struct Responder<T> {
    target: AmsAddr,
    source: AmsAddr,
    invoke_id: InvokeId,
    command: AdsCommand,
    answered: bool,
    id: RequestId,
    registry: Registry,
    sum: SumLayout,
    _data: PhantomData<fn() -> T>,
}

impl<T> Responder<T> {
    /// The client that sent the request. The answer goes here.
    pub fn target(&self) -> AmsAddr {
        self.target
    }

    /// This server. The answer comes from here.
    pub fn source(&self) -> AmsAddr {
        self.source
    }

    /// The invoke ID of the request. The client matches the answer to its request with it.
    pub fn invoke_id(&self) -> InvokeId {
        self.invoke_id
    }

    /// Answers with an error code.
    ///
    /// [`AdsReturnCode::Ok`] is not an error, so it is sent as
    /// [`AdsErrDeviceError`](AdsReturnCode::AdsErrDeviceError).
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the connection has ended.
    pub fn err(mut self, code: AdsReturnCode) -> crate::Result<()> {
        let code = if code == AdsReturnCode::Ok {
            AdsReturnCode::AdsErrDeviceError
        } else {
            code
        };
        let frame = error_resp_frame(self.target, self.source, self.command, self.invoke_id, code);
        self.send(frame)
    }

    /// Whether the request can still be answered. `false` once it was aborted because the server
    /// shut down or the connection ended.
    pub(crate) fn is_pending(&self) -> bool {
        self.registry.is_pending(self.id)
    }

    /// Creates a responder for a request header exactly as it was received. The addresses are
    /// swapped here, and nowhere else.
    fn from_request_header(header: &AdsHeader, registry: Registry) -> Self {
        let request = PendingRequest {
            target: *header.source(),
            source: *header.target(),
            command: header.command_id(),
            invoke_id: header.invoke_id(),
        };
        Self {
            target: request.target,
            source: request.source,
            invoke_id: request.invoke_id,
            command: request.command,
            answered: false,
            id: registry.register(request),
            registry,
            sum: SumLayout::default(),
            _data: PhantomData,
        }
    }

    /// Sends the answer and marks the responder as answered. Every `ok` and `err` goes
    /// through here, so none of them can forget to set `answered`.
    fn send(&mut self, frame: AmsFrame) -> crate::Result<()> {
        self.answered = true;
        self.registry.answer(self.id, frame)
    }
}

impl<T> Drop for Responder<T> {
    fn drop(&mut self) {
        if !self.answered {
            self.registry.abort(self.id);
        }
    }
}

/// Builds a responder from a parsed request. Implemented once per request type, next to the
/// `ok` for its response type.
pub trait FromRequest<R>: Sized {
    /// Creates the responder that answers `req`, and registers the request with `registry`.
    fn from_request(req: &R, registry: Registry) -> Self;
}

/// Builds a response that carries `code` in its header and no payload.
///
/// Every error the server sends is built here: by [`Responder::err`], by the [`Registry`] when it
/// aborts a request, and by the reader when it rejects a request itself.
pub fn error_resp_frame(
    target: AmsAddr,
    source: AmsAddr,
    command: AdsCommand,
    invoke_id: InvokeId,
    code: AdsReturnCode,
) -> AmsFrame {
    let header = AdsHeader::new(
        target,
        source,
        command,
        StateFlag::tcp_ads_response(),
        0,
        code,
        invoke_id,
    );
    AmsFrame::new(AmsCommand::AdsCommand, header.to_bytes())
}
