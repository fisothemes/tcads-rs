use super::{AdsRequest, Registry, sum};
use crate::tasks::blocking::responder::{FromRequest, Responder, error_resp_frame};
use std::io::Read;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use tcads_core::protocol::{
    AdsAddDeviceNotificationRequest, AdsDeleteDeviceNotificationRequest, AdsReadDeviceInfoRequest,
    AdsReadRequest, AdsReadStateRequest, AdsReadWriteRequest, AdsWriteControlRequest,
    AdsWriteRequest, RouterNotification,
};
use tcads_core::{AdsCommand, AdsHeader, AdsReturnCode, AmsCommand, AmsFrame};
use tcads_io::blocking::AmsReader;

/// Spawns a dedicated reader thread that turns incoming frames into [`AdsRequest`]s.
///
/// Every ADS request with a readable header gets exactly one answer. Either its [`Responder`]
/// goes to the user through the returned [`Receiver`], or the reader answers it itself:
///
/// - `Ok` for a request to end a subscription. The user receives
///   [`AdsRequest::NotificationClosed`]. A sum delete gets one result per handle.
/// - `AdsErrDeviceNotifyHndInvalid` for a request to end a subscription that does not exist or
///   belongs to another client.
/// - `AdsErrDeviceSrvNotSupp` for a command the server does not handle yet.
/// - `AdsErrDeviceInvalidSize` for a sum read whose answer would not fit in one frame.
/// - `AdsErrDeviceInvalidParm` for a request whose body does not parse, a request sent with
///   the response flag set, or a request that already carries an error code.
///
/// Some frames are dropped without an answer, because nobody is waiting for one:
///
/// - Device notifications. One that comes back because its client could not be reached ends every
///   subscription of that client, and the user receives [`AdsRequest::NotificationClosed`] for
///   each.
/// - Responses that carry an error code. Answering these could bounce errors back and forth
///   forever.
/// - Frames without a readable ADS header, because there is no address to answer.
///
/// The thread exits when the connection closes, when the router sends a `PortClose`, or when
/// the [`Receiver`] is dropped and the next request cannot be delivered.
pub struct AmsRequestReader;

impl AmsRequestReader {
    /// Spawns the reader thread.
    ///
    /// Returns a [`Receiver`] for the requests and a [`JoinHandle`] that yields the error the
    /// thread stopped with, or `Ok(())` if the connection closed normally.
    ///
    /// Requests are registered with `registry` as they arrive. The thread closes it on the way
    /// out, which aborts every unanswered request and lets the writer thread exit.
    pub fn spawn<R: Read + Send + 'static>(
        registry: Registry,
        reader: AmsReader<R>,
    ) -> (Receiver<AdsRequest>, JoinHandle<crate::Result<()>>) {
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let registry = CloseOnDrop(registry);
            let registry = &registry.0;

            for result in reader.incoming() {
                let frame = result?;

                match frame.header().command() {
                    AmsCommand::RouterNotification => {
                        if let Ok(notif) = RouterNotification::try_from_frame(&frame) {
                            tx.send(AdsRequest::RouterState(notif.state()))?;
                        }
                    }
                    AmsCommand::AdsCommand => {
                        let Ok((header, _)) = AdsHeader::parse_prefix(frame.payload()) else {
                            continue;
                        };

                        // Checked before the flags: TwinCAT sends notifications without the
                        // response flag, so they would pass for requests.
                        if header.command_id() == AdsCommand::AdsDeviceNotification {
                            for event in undeliverable(&header, registry) {
                                tx.send(event)?;
                            }
                            continue;
                        }

                        let is_response = header.state_flags().is_response();
                        let is_error = !header.error_code().is_success();

                        // An error response ends an exchange. Answering it could bounce
                        // errors back and forth forever.
                        if is_response && is_error {
                            continue;
                        }

                        // A malformed request: its sender may be waiting on the invoke ID.
                        if is_response || is_error {
                            reject(&header, AdsReturnCode::AdsErrDeviceInvalidParm, registry);
                            continue;
                        }

                        // A sum delete can end many subscriptions, and so become many events.
                        if header.command_id() == AdsCommand::AdsReadWrite
                            && let Ok(req) = AdsReadWriteRequest::try_from(&frame)
                            && let Some(ended) = sum::delete_notifications(&req, registry)
                        {
                            match ended {
                                Ok(events) => {
                                    for event in events {
                                        tx.send(event)?;
                                    }
                                }
                                Err(code) => reject(&header, code, registry),
                            }
                            continue;
                        }

                        match to_request(&frame, &header, registry) {
                            Ok(request) => tx.send(request)?,
                            Err(code) => reject(&header, code, registry),
                        }
                    }
                    AmsCommand::PortClose => break,
                    _ => {}
                }
            }

            Ok(())
        });

        (rx, handle)
    }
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

/// Closes the registry when the reader thread ends, even if it panics.
struct CloseOnDrop(Registry);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Answers a request the reader does not pass on, with only an error code.
///
/// Fails only once the connection is closing, when there is nobody left to tell.
fn reject(request: &AdsHeader, code: AdsReturnCode, registry: &Registry) {
    let _ = registry.send(error_resp_frame(
        *request.source(),
        *request.target(),
        request.command_id(),
        request.invoke_id(),
        code,
    ));
}
