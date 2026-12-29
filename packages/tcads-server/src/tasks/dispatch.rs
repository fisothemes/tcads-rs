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
