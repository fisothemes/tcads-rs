use super::ProtocolError;
use crate::AmsFrame;
use crate::ads::{AdsCommand, AdsError, AdsHeader, AdsReturnCode, StateFlag, StateFlagError};
use crate::ams::AmsCommand;

/// Parses an AMS Frame and checks if it's an ADS frame.
pub fn parse_ads_frame(
    frame: &AmsFrame,
    expected_ads_cmd: AdsCommand,
    is_request: bool,
) -> Result<(AdsHeader, &[u8]), ProtocolError> {
    validate_ams_command(frame, AmsCommand::AdsCommand)?;

    let (ads_header, payload) = AdsHeader::parse_prefix(frame.payload()).map_err(AdsError::from)?;

    validate_ads_command(&ads_header, expected_ads_cmd)?;

    let flags = ads_header.state_flags();

    if is_request && !flags.is_request() {
        return Err(AdsError::from(StateFlagError::UnexpectedStateFlag {
            expected: vec![StateFlag::tcp_ads_request(), StateFlag::udp_ads_request()],
            got: flags,
        })
        .into());
    }
    if !is_request && !flags.is_response() {
        return Err(AdsError::from(StateFlagError::UnexpectedStateFlag {
            expected: vec![StateFlag::tcp_ads_response(), StateFlag::udp_ads_response()],
            got: flags,
        })
        .into());
    }

    Ok((ads_header, payload))
}

/// Parses an AMS frame with an ADS response, and returns an error if its header has one.
///
/// What follows the header is not a normal response then. If the router can't deliver a request, it
/// sends the data of the request back. `tcads-server` sends no data with an error.
pub(crate) fn parse_ads_response(
    frame: &AmsFrame,
    expected_ads_cmd: AdsCommand,
) -> Result<(AdsHeader, &[u8]), ProtocolError> {
    let (header, payload) = parse_ads_frame(frame, expected_ads_cmd, false)?;

    match header.error_code() {
        AdsReturnCode::Ok => Ok((header, payload)),
        code => Err(ProtocolError::HeaderError(code)),
    }
}

/// Validates the AMS frame's command.
pub fn validate_ams_command(frame: &AmsFrame, expected: AmsCommand) -> Result<(), ProtocolError> {
    if frame.header().command() != expected {
        return Err(ProtocolError::UnexpectedAmsCommand {
            expected,
            got: frame.header().command(),
        });
    }
    Ok(())
}

/// Validates the ADS frame's command.
pub fn validate_ads_command(header: &AdsHeader, expected: AdsCommand) -> Result<(), ProtocolError> {
    if header.command_id() != expected {
        return Err(ProtocolError::UnexpectedAdsCommand {
            expected,
            got: header.command_id(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::*;

    /// A response with `code` in its header.
    fn response(command: AdsCommand, code: AdsReturnCode, payload: &[u8]) -> AmsFrame {
        let header = AdsHeader::new(
            "1.2.3.4.1.1:33000".parse().unwrap(),
            "1.2.3.4.1.1:26999".parse().unwrap(),
            command,
            StateFlag::tcp_ads_response(),
            payload.len() as u32,
            code,
            1,
        );
        AmsFrame::new(
            AmsCommand::AdsCommand,
            [&header.to_bytes()[..], payload].concat(),
        )
    }

    #[test]
    fn responses_return_the_error_in_the_header() {
        // A server can send only the header. The router can also send a code, or the data of the
        // request.
        for payload in [
            &[][..],
            &[0; 4],
            &[0x20, 0x40, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0],
        ] {
            macro_rules! check {
                ($($response:ident: $command:ident),* $(,)?) => {$(
                    let frame = response(AdsCommand::$command, AdsReturnCode::ErrTargetPortNotFound, payload);
                    let error = $response::try_from(&frame).unwrap_err();
                    assert!(
                        matches!(
                            error,
                            ProtocolError::HeaderError(AdsReturnCode::ErrTargetPortNotFound)
                        ),
                        "{}: {error:?}",
                        stringify!($response),
                    );
                )*};
            }
            check! {
                AdsReadDeviceInfoResponse: AdsReadDeviceInfo,
                AdsReadStateResponse: AdsReadState,
                AdsWriteControlResponse: AdsWriteControl,
                AdsReadResponse: AdsRead,
                AdsWriteResponse: AdsWrite,
                AdsReadWriteResponse: AdsReadWrite,
                AdsAddDeviceNotificationResponse: AdsAddDeviceNotification,
                AdsDeleteDeviceNotificationResponse: AdsDeleteDeviceNotification,
            }
        }
    }

    /// `tcads-client` checks the header itself.
    #[test]
    fn parse_ads_frame_leaves_the_error_to_the_caller() {
        let frame = response(
            AdsCommand::AdsRead,
            AdsReturnCode::ErrTargetPortNotFound,
            &[],
        );
        let (header, _) = parse_ads_frame(&frame, AdsCommand::AdsRead, false).unwrap();
        assert_eq!(header.error_code(), AdsReturnCode::ErrTargetPortNotFound);
    }

    /// This is how TwinCAT's own devices report an error.
    #[test]
    fn an_error_after_the_header_is_in_the_result() {
        let code = AdsReturnCode::AdsErrDeviceInvalidOffset;
        let payload = [&code.to_bytes()[..], &[0; 4]].concat();
        let frame = response(AdsCommand::AdsRead, AdsReturnCode::Ok, &payload);
        assert_eq!(AdsReadResponse::try_from(&frame).unwrap().result(), code);
    }
}
