//! Responders answer ADS requests.
//!
//! [`Responder<T>`] is generic over the response type `T`. What every command shares (the
//! addresses, the invoke ID, error answers and the drop guard) lives on `impl<T> Responder<T>`.
//! Each response type adds its own `ok` in its own file.

use super::registry::{PendingRequest, Registry, RequestId};
use std::marker::PhantomData;
use tcads_core::protocol::{
    AdsAddDeviceNotificationResponse, AdsDeleteDeviceNotificationResponse,
    AdsReadDeviceInfoResponse, AdsReadResponse, AdsReadStateResponse, AdsReadWriteResponse,
    AdsWriteControlResponse, AdsWriteResponse,
};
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
/// A responder that is dropped without an answer replies `AdsErrDeviceSrvNotSupp`, so the client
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

    /// Answers with `AdsErrDeviceAborted`, for an `ok` that cannot build its answer.
    fn abort(&mut self) {
        self.answered = true;
        self.registry
            .refuse(self.id, AdsReturnCode::AdsErrDeviceAborted);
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
            self.registry
                .refuse(self.id, AdsReturnCode::AdsErrDeviceSrvNotSupp);
        }
    }
}

/// Builds a responder from a parsed request. Implemented once per request type, next to the
/// `ok` for its response type.
pub trait FromRequest<R>: Sized {
    /// Creates the responder that answers `req`, and registers the request with `registry`.
    fn from_request(req: &R, registry: Registry) -> Self;
}

/// Builds a response with an error. As in TwinCAT, `code` is the result in the data, and the rest of
/// the data is zero. For a command without a known response, `code` is in the header instead.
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
    let length = match command {
        AdsCommand::AdsReadDeviceInfo => AdsReadDeviceInfoResponse::PAYLOAD_SIZE,
        AdsCommand::AdsRead => AdsReadResponse::MIN_PAYLOAD_SIZE,
        AdsCommand::AdsWrite => AdsWriteResponse::PAYLOAD_SIZE,
        AdsCommand::AdsReadState => AdsReadStateResponse::PAYLOAD_SIZE,
        AdsCommand::AdsWriteControl => AdsWriteControlResponse::PAYLOAD_SIZE,
        AdsCommand::AdsAddDeviceNotification => AdsAddDeviceNotificationResponse::PAYLOAD_SIZE,
        AdsCommand::AdsDeleteDeviceNotification => {
            AdsDeleteDeviceNotificationResponse::PAYLOAD_SIZE
        }
        AdsCommand::AdsReadWrite => AdsReadWriteResponse::MIN_PAYLOAD_SIZE,
        _ => 0,
    };
    let (header_code, mut data) = match length {
        0 => (code, Vec::new()),
        _ => (AdsReturnCode::Ok, code.to_bytes().to_vec()),
    };
    data.resize(length, 0);

    let header = AdsHeader::new(
        target,
        source,
        command,
        StateFlag::tcp_ads_response(),
        length as u32,
        header_code,
        invoke_id,
    );
    AmsFrame::new(
        AmsCommand::AdsCommand,
        [&header.to_bytes()[..], &data].concat(),
    )
}

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::*;
    use crate::Error;
    use crate::tasks::AdsRequest;
    use crate::tasks::test_util::{Connection, client, header, read, server};
    use tcads_core::protocol::{
        AdsReadDeviceInfoRequest, AdsReadStateRequest, AdsWriteRequestOwned,
    };
    use tcads_core::{AdsDeviceVersion, AdsState};

    #[test]
    fn an_answer_goes_back_to_the_client() {
        let connection = Connection::new();
        let AdsRequest::Read { responder, .. } = connection.request(&read(client(3), 9, 4)) else {
            panic!("not a read");
        };
        assert_eq!(
            (responder.target(), responder.source()),
            (client(3), server())
        );
        assert_eq!(responder.invoke_id(), 9);

        responder.ok([1, 2]).unwrap();
        let frame = connection.answer();
        let response = AdsReadResponse::try_from(&frame).unwrap();
        assert_eq!(response.data(), [1, 2]);
        assert_eq!(*response.header().target(), client(3));
        assert_eq!(*response.header().source(), server());
        assert_eq!(response.header().invoke_id(), 9);
    }

    #[test]
    fn a_request_can_be_refused() {
        // `Ok` is not an error, so the client must not take it for success.
        for (code, sent) in [
            (
                AdsReturnCode::AdsErrDeviceInvalidOffset,
                AdsReturnCode::AdsErrDeviceInvalidOffset,
            ),
            (AdsReturnCode::Ok, AdsReturnCode::AdsErrDeviceError),
        ] {
            let connection = Connection::new();
            match connection.request(&read(client(1), 2, 4)) {
                AdsRequest::Read { responder, .. } => responder.err(code).unwrap(),
                request => panic!("unexpected {request:?}"),
            }
            connection.assert_refused(client(1), 2, sent);
        }
    }

    /// Every response type has to be able to read its error.
    #[test]
    fn an_error_is_the_result_of_the_response() {
        let code = AdsReturnCode::AdsErrDeviceInvalidOffset;
        let refused = |command| error_resp_frame(client(1), server(), command, 7, code);
        macro_rules! check {
            ($($command:ident: $response:ident),* $(,)?) => {$(
                let frame = refused(AdsCommand::$command);
                let response = $response::try_from(&frame).unwrap();
                assert_eq!(response.result(), code);
                assert_eq!(response.header().error_code(), AdsReturnCode::Ok);
            )*};
        }
        check! {
            AdsReadDeviceInfo: AdsReadDeviceInfoResponse,
            AdsRead: AdsReadResponse,
            AdsWrite: AdsWriteResponse,
            AdsReadState: AdsReadStateResponse,
            AdsWriteControl: AdsWriteControlResponse,
            AdsAddDeviceNotification: AdsAddDeviceNotificationResponse,
            AdsDeleteDeviceNotification: AdsDeleteDeviceNotificationResponse,
            AdsReadWrite: AdsReadWriteResponse,
        }

        // The bytes that a TwinCAT 3 PLC sends for a read.
        let frame = refused(AdsCommand::AdsRead);
        assert_eq!(frame.payload()[32..], [0x03, 0x07, 0, 0, 0, 0, 0, 0]);

        // The data of an unknown command is unknown too.
        let unknown = refused(AdsCommand::from(99));
        assert_eq!(header(&unknown).error_code(), code);
        assert_eq!(header(&unknown).length(), 0);
    }

    #[test]
    fn a_dropped_responder_refuses_the_request() {
        let connection = Connection::new();
        drop(connection.request(&read(client(1), 2, 4)));
        connection.assert_refused(client(1), 2, AdsReturnCode::AdsErrDeviceSrvNotSupp);
    }

    #[test]
    fn answering_after_a_shutdown_is_an_error() {
        let connection = Connection::new();
        let request = connection.request(&read(client(1), 2, 4));
        assert!(request.is_live());
        connection.registry.close();
        connection.sent();

        assert!(!request.is_live());
        let AdsRequest::Read { responder, .. } = request else {
            panic!("not a read");
        };
        assert!(matches!(responder.ok([1]), Err(Error::Disconnected)));
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn state_and_writes_are_answered() {
        let connection = Connection::new();
        let state = AdsReadStateRequest::new(server(), client(1), 1).into_frame();
        match connection.request(&state) {
            AdsRequest::ReadState(responder) => responder.ok(AdsState::Stop, 7).unwrap(),
            request => panic!("unexpected {request:?}"),
        }
        let response = AdsReadStateResponse::try_from(&connection.answer()).unwrap();
        assert_eq!(
            (response.ads_state(), response.device_state()),
            (AdsState::Stop, 7)
        );

        let write =
            AdsWriteRequestOwned::new(server(), client(1), 2, 1.into(), 2.into(), [1, 2, 3]);
        match connection.request(&write.into_frame()) {
            AdsRequest::Write {
                data, responder, ..
            } => {
                assert_eq!(data, [1, 2, 3]);
                responder.ok().unwrap();
            }
            request => panic!("unexpected {request:?}"),
        }
        let response = AdsWriteResponse::try_from(&connection.answer()).unwrap();
        assert_eq!(response.result(), AdsReturnCode::Ok);
    }

    #[test]
    fn a_device_name_that_is_too_long_refuses_the_request() {
        let connection = Connection::new();
        let info = AdsReadDeviceInfoRequest::new(server(), client(1), 1).into_frame();
        let answer = |name: &str| match connection.request(&info) {
            AdsRequest::ReadDeviceInfo(responder) => {
                responder.ok(AdsDeviceVersion::new(1, 2, 3), name)
            }
            request => panic!("unexpected {request:?}"),
        };

        answer("Rust Server").unwrap();
        let response = AdsReadDeviceInfoResponse::try_from(&connection.answer()).unwrap();
        assert_eq!(response.device_name().to_string(), "Rust Server");

        assert!(answer("A name with more than 15 characters").is_err());
        connection.assert_refused(client(1), 1, AdsReturnCode::AdsErrDeviceAborted);
    }
}
