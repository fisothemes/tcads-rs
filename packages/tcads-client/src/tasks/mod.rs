use tcads_core::protocol::AdsReadWriteResponse;
use tcads_core::{
    AdsHeader, AdsNotificationHandle, AdsReturnCode, InvokeId, SumAddNotificationResponse,
};

#[cfg(feature = "blocking")]
pub mod blocking;
#[cfg(feature = "tokio")]
pub mod tokio;

/// Identifies the type of pending request for routing incoming responses.
#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub enum AmsRequestDispatchKey {
    AdsCommand(InvokeId),
    PortConnect,
    GetLocalNetId,
}

/// Reads the result of each item out of the reply to a sum add notification.
///
/// Returns an empty list if the whole request failed or the reply does not parse. The caller of
/// the request receives the same reply, and reports the error.
fn sum_add_notification_results(
    header: &AdsHeader,
    payload: &[u8],
) -> Vec<Result<AdsNotificationHandle, AdsReturnCode>> {
    if !header.error_code().is_success() {
        return Vec::new();
    }
    match AdsReadWriteResponse::parse_payload(payload) {
        Ok((code, data)) if code.is_success() => SumAddNotificationResponse::new(data)
            .map(|response| response.iter().collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}
