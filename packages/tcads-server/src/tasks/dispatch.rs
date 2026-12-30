//! What the reader does with each frame, blocking or Tokio.
//!
//! The rules are listed in the [`tasks`](super) docs.

use super::load::{Admission, request_bytes};
use super::responder::{FromRequest, Responder, error_resp_frame};
use super::{AdsRequest, Registry, sum};
use std::ops::ControlFlow;
use tcads_core::protocol::{
    AdsAddDeviceNotificationRequest, AdsDeleteDeviceNotificationRequest, AdsReadDeviceInfoRequest,
    AdsReadRequest, AdsReadStateRequest, AdsReadWriteRequest, AdsWriteControlRequest,
    AdsWriteRequest, RouterNotification,
};
use tcads_core::{AdsCommand, AdsHeader, AdsReturnCode, AmsCommand, AmsFrame};

/// Handles one frame from the router: passes what the user should see to `deliver`, and answers
/// or drops the rest.
///
/// Returns [`ControlFlow::Break`] when the router closed the port, and the reader should stop.
///
/// # Errors
///
/// The error of `deliver`, when nobody receives the requests any more.
pub(super) fn dispatch(
    frame: &AmsFrame,
    registry: &Registry,
    deliver: impl Fn(AdsRequest) -> crate::Result<()>,
) -> crate::Result<ControlFlow<()>> {
    match frame.header().command() {
        AmsCommand::RouterNotification => {
            if let Ok(notif) = RouterNotification::try_from_frame(frame) {
                deliver(AdsRequest::RouterState(notif.state()))?;
            }
        }
        AmsCommand::AdsCommand => {
            dispatch_ads(frame, registry, deliver)?;
        }
        AmsCommand::PortClose => return Ok(ControlFlow::Break(())),
        _ => {}
    }

    Ok(ControlFlow::Continue(()))
}

/// Handles one ADS frame. See [`dispatch`].
fn dispatch_ads(
    frame: &AmsFrame,
    registry: &Registry,
    deliver: impl Fn(AdsRequest) -> crate::Result<()>,
) -> crate::Result<()> {
    let Ok((header, _)) = AdsHeader::parse_prefix(frame.payload()) else {
        return Ok(());
    };

    // Checked before the flags: TwinCAT sends notifications without the response flag, so they
    // would pass for requests.
    if header.command_id() == AdsCommand::AdsDeviceNotification {
        for event in undeliverable(&header, registry) {
            deliver(event)?;
        }
        return Ok(());
    }

    let is_response = header.state_flags().is_response();
    let is_error = !header.error_code().is_success();

    // An error response ends an exchange. Answering it could bounce errors back and forth forever.
    if is_response && is_error {
        return Ok(());
    }

    // Every frame from here on gets an answer, and answers take up memory until they are written.
    let command = header.command_id();
    let admission = registry.admit(request_bytes(command, frame));
    if admission == Admission::Ignore {
        return Ok(());
    }

    // A malformed request: its sender may be waiting on the invoke ID.
    if is_response || is_error {
        reject(&header, AdsReturnCode::AdsErrDeviceInvalidParm, registry);
        return Ok(());
    }

    // A sum delete can end many subscriptions, and so become many events.
    if command == AdsCommand::AdsReadWrite
        && let Ok(req) = AdsReadWriteRequest::try_from(frame)
        && let Some(ended) = sum::delete_notifications(&req, registry)
    {
        match ended {
            Ok(events) => {
                for event in events {
                    deliver(event)?;
                }
            }
            Err(code) => reject(&header, code, registry),
        }
        return Ok(());
    }

    // Ending a subscription is always possible. It gives the server less to do.
    if admission == Admission::Refuse && command != AdsCommand::AdsDeleteDeviceNotification {
        reject(&header, AdsReturnCode::AdsErrDeviceBusy, registry);
        return Ok(());
    }

    match to_request(frame, &header, registry) {
        Ok(request) => deliver(request)?,
        Err(code) => reject(&header, code, registry),
    }

    Ok(())
}

/// Turns a request frame into an [`AdsRequest`], or returns the code to reject it with.
fn to_request(
    frame: &AmsFrame,
    header: &AdsHeader,
    registry: &Registry,
) -> Result<AdsRequest, AdsReturnCode> {
    let invalid = |_| AdsReturnCode::AdsErrDeviceInvalidParm;

    match header.command_id() {
        AdsCommand::AdsReadDeviceInfo => {
            let req = AdsReadDeviceInfoRequest::try_from(frame).map_err(invalid)?;
            Ok(AdsRequest::ReadDeviceInfo(Responder::from_request(
                &req,
                registry.clone(),
            )))
        }
        AdsCommand::AdsRead => {
            let req = AdsReadRequest::try_from(frame).map_err(invalid)?;
            Ok(AdsRequest::Read {
                index_group: req.index_group(),
                index_offset: req.index_offset(),
                length: req.length(),
                responder: Responder::from_request(&req, registry.clone()),
            })
        }
        AdsCommand::AdsWrite => {
            let req = AdsWriteRequest::try_from(frame).map_err(invalid)?;
            Ok(AdsRequest::Write {
                index_group: req.index_group(),
                index_offset: req.index_offset(),
                data: req.data().to_vec(),
                responder: Responder::from_request(&req, registry.clone()),
            })
        }
        AdsCommand::AdsReadWrite => {
            let req = AdsReadWriteRequest::try_from(frame).map_err(invalid)?;
            if let Some(request) = sum::to_request(&req, registry) {
                return request;
            }
            Ok(AdsRequest::ReadWrite {
                index_group: req.index_group(),
                index_offset: req.index_offset(),
                read_length: req.read_length(),
                data: req.data().to_vec(),
                responder: Responder::from_request(&req, registry.clone()),
            })
        }
        AdsCommand::AdsReadState => {
            let req = AdsReadStateRequest::try_from(frame).map_err(invalid)?;
            Ok(AdsRequest::ReadState(Responder::from_request(
                &req,
                registry.clone(),
            )))
        }
        AdsCommand::AdsWriteControl => {
            let req = AdsWriteControlRequest::try_from(frame).map_err(invalid)?;
            Ok(AdsRequest::WriteControl {
                ads_state: req.ads_state(),
                device_state: req.device_state(),
                data: req.data().to_vec(),
                responder: Responder::from_request(&req, registry.clone()),
            })
        }
        AdsCommand::AdsAddDeviceNotification => {
            let req = AdsAddDeviceNotificationRequest::try_from(frame).map_err(invalid)?;
            Ok(AdsRequest::AddNotification {
                index_group: req.index_group(),
                index_offset: req.index_offset(),
                attributes: req.attributes().clone(),
                responder: Responder::from_request(&req, registry.clone()),
            })
        }
        AdsCommand::AdsDeleteDeviceNotification => {
            let req = AdsDeleteDeviceNotificationRequest::try_from(frame).map_err(invalid)?;
            let (handle, client) = (req.handle(), *header.source());
            if !registry.unsubscribe_client(handle, client, header.invoke_id()) {
                return Err(AdsReturnCode::AdsErrDeviceNotifyHndInvalid);
            }
            Ok(AdsRequest::NotificationClosed { handle, client })
        }
        _ => Err(AdsReturnCode::AdsErrDeviceSrvNotSupp),
    }
}

/// Handles one of our own notifications coming back because the router could not deliver it: ends
/// every subscription of the unreachable client.
fn undeliverable(header: &AdsHeader, registry: &Registry) -> Vec<AdsRequest> {
    if !matches!(
        header.error_code(),
        AdsReturnCode::ErrTargetPortNotFound | AdsReturnCode::ErrTargetMachineNotFound
    ) {
        return Vec::new();
    }

    // Whether the router swaps the addresses is not documented, so try both. Ours never matches
    // a client.
    [*header.target(), *header.source()]
        .into_iter()
        .flat_map(|client| {
            registry
                .remove_client(client)
                .into_iter()
                .map(move |handle| AdsRequest::NotificationClosed { handle, client })
        })
        .collect()
}

/// Answers a request the reader does not pass on, with only an error code.
///
/// Fails only once the connection is closing, when there is nobody left to tell.
fn reject(request: &AdsHeader, code: AdsReturnCode, registry: &Registry) {
    let _ = registry.reject(error_resp_frame(
        *request.source(),
        *request.target(),
        request.command_id(),
        request.invoke_id(),
        code,
    ));
}

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::*;
    use crate::tasks::test_util::{Connection, add_notification, client, header, read, server};
    use tcads_core::protocol::RouterState;
    use tcads_core::{AmsAddr, StateFlag};

    /// A frame with any content.
    fn frame(
        command: AdsCommand,
        source: AmsAddr,
        flags: StateFlag,
        code: AdsReturnCode,
        data: &[u8],
    ) -> AmsFrame {
        let length = data.len() as u32;
        let header = AdsHeader::new(server(), source, command, flags, length, code, 5);
        AmsFrame::new(
            AmsCommand::AdsCommand,
            [&header.to_bytes()[..], data].concat(),
        )
    }

    fn delete(source: AmsAddr, handle: u32) -> AmsFrame {
        let command = AdsCommand::AdsDeleteDeviceNotification;
        let flags = StateFlag::tcp_ads_request();
        frame(
            command,
            source,
            flags,
            AdsReturnCode::Ok,
            &handle.to_le_bytes(),
        )
    }

    #[test]
    fn the_fields_of_a_request_are_passed_on() {
        let connection = Connection::new();
        assert!(matches!(
            connection.request(&read(client(1), 1, 4)),
            AdsRequest::Read { index_group, index_offset, length: 4, .. }
                if index_group == 1.into() && index_offset == 2.into()
        ));
        assert!(matches!(
            connection.request(&add_notification(client(1), 1)),
            AdsRequest::AddNotification { attributes, .. } if attributes.length() == 4
        ));
    }

    #[test]
    fn the_state_of_the_router_is_passed_on() {
        let connection = Connection::new();
        let state = u32::from(RouterState::Stop).to_le_bytes();
        let frame = AmsFrame::new(AmsCommand::RouterNotification, state);
        assert!(matches!(
            connection.request(&frame),
            AdsRequest::RouterState(RouterState::Stop)
        ));
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn a_port_close_ends_the_reader() {
        let connection = Connection::new();
        let frame = AmsFrame::empty(AmsCommand::PortClose);
        let flow = dispatch(&frame, &connection.registry, |_| Ok(())).unwrap();
        assert_eq!(flow, ControlFlow::Break(()));
    }

    #[test]
    fn broken_requests_are_refused() {
        let (request, response) = (StateFlag::tcp_ads_request(), StateFlag::tcp_ads_response());
        let ok = AdsReturnCode::Ok;
        let invalid = AdsReturnCode::AdsErrDeviceInvalidParm;
        let code = AdsReturnCode::AdsErrDeviceError;
        for (frame, expected) in [
            // Data that is too short, a response, and a request with an error.
            (
                frame(AdsCommand::AdsRead, client(1), request, ok, &[1]),
                invalid,
            ),
            (
                frame(AdsCommand::AdsRead, client(1), response, ok, &[0; 12]),
                invalid,
            ),
            (
                frame(AdsCommand::AdsRead, client(1), request, code, &[0; 12]),
                invalid,
            ),
            (
                frame(AdsCommand::from(99), client(1), request, ok, &[]),
                AdsReturnCode::AdsErrDeviceSrvNotSupp,
            ),
        ] {
            let connection = Connection::new();
            assert!(connection.receive(&frame).is_empty());
            connection.assert_refused(client(1), 5, expected);
        }
    }

    /// Answering an error could send errors back and forth forever.
    #[test]
    fn errors_and_unreadable_frames_get_no_answer() {
        let connection = Connection::new();
        let flags = StateFlag::tcp_ads_response();
        let code = AdsReturnCode::ErrTargetPortNotFound;
        for frame in [
            frame(AdsCommand::AdsRead, client(1), flags, code, &[]),
            AmsFrame::new(AmsCommand::AdsCommand, [1, 2, 3]),
            AmsFrame::empty(AmsCommand::GetLocalNetId),
        ] {
            assert!(connection.receive(&frame).is_empty());
            assert!(connection.sent().is_empty());
        }
    }

    #[test]
    fn a_client_can_end_its_subscription() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(1));
        let handle = notifier.handle().as_u32();

        // Not the one of another client, and not one that does not exist.
        let invalid = AdsReturnCode::AdsErrDeviceNotifyHndInvalid;
        for (source, handle) in [(client(2), handle), (client(1), handle + 1)] {
            assert!(connection.receive(&delete(source, handle)).is_empty());
            connection.assert_refused(source, 5, invalid);
        }

        assert!(matches!(
            connection.request(&delete(client(1), handle)),
            AdsRequest::NotificationClosed { handle, .. } if handle == notifier.handle()
        ));
        assert_eq!(header(&connection.answer()).error_code(), AdsReturnCode::Ok);
        assert!(!notifier.is_open());
    }

    #[test]
    fn a_notification_that_comes_back_ends_the_subscriptions_of_its_client() {
        let connection = Connection::new();
        let (gone, other) = (
            connection.subscribe(client(1)),
            connection.subscribe(client(2)),
        );
        let returned = |code| {
            let flags = StateFlag::tcp_ads_request();
            frame(
                AdsCommand::AdsDeviceNotification,
                client(1),
                flags,
                code,
                &[],
            )
        };

        // Other errors do not mean that the client is gone.
        let busy = returned(AdsReturnCode::AdsErrDeviceBusy);
        assert!(connection.receive(&busy).is_empty());
        assert!(gone.is_open());

        let not_found = returned(AdsReturnCode::ErrTargetPortNotFound);
        assert!(matches!(
            connection.request(&not_found),
            AdsRequest::NotificationClosed { handle, .. } if handle == gone.handle()
        ));
        assert!(!gone.is_open() && other.is_open());
        assert!(connection.sent().is_empty());
    }

    #[test]
    fn a_busy_server_refuses_requests_but_ends_subscriptions() {
        let connection = Connection::new();
        let notifier = connection.subscribe(client(1));
        // Each one waits for its answer.
        let mut waiting: Vec<_> = (0..10_000)
            .map(|id| connection.request(&read(client(1), id, 0)))
            .collect();

        assert!(connection.receive(&read(client(1), 5, 0)).is_empty());
        connection.assert_refused(client(1), 5, AdsReturnCode::AdsErrDeviceBusy);

        let delete = delete(client(1), notifier.handle().as_u32());
        assert_eq!(connection.receive(&delete).len(), 1);
        connection.sent();

        // An answer that is sent makes room for one request.
        waiting.pop();
        connection.sent();
        assert_eq!(connection.receive(&read(client(1), 5, 0)).len(), 1);
    }
}
