use std::sync::{Arc, Weak};
use tcads_core::protocol::AdsReadWriteResponse;
use tcads_core::{
    AdsHeader, AdsNotificationHandle, AdsReturnCode, AmsFrame, InvokeId, SumAddNotificationResponse,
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

/// A frame in the queue to the writer.
#[derive(Debug)]
pub struct QueuedFrame {
    frame: AmsFrame,
    /// Gone once nobody waits for the answer. `None` if the frame is sent in any case.
    caller: Option<Weak<()>>,
}

impl QueuedFrame {
    /// A frame that is only sent if `caller` still exists by then.
    pub(crate) fn for_caller(frame: AmsFrame, caller: &Arc<()>) -> Self {
        Self {
            frame,
            caller: Some(Arc::downgrade(caller)),
        }
    }

    /// The frame to send, or `None` if its caller gave up.
    pub fn into_frame(self) -> Option<AmsFrame> {
        let is_abandoned = self.caller.is_some_and(|caller| caller.strong_count() == 0);
        (!is_abandoned).then_some(self.frame)
    }
}

impl From<AmsFrame> for QueuedFrame {
    fn from(frame: AmsFrame) -> Self {
        Self {
            frame,
            caller: None,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::{AdsCommand, AmsCommand, StateFlag};

    #[test]
    fn a_frame_is_dropped_once_its_caller_is_gone() {
        let frame = AmsFrame::empty(AmsCommand::AdsCommand);
        let caller = Arc::new(());

        let queued = QueuedFrame::for_caller(frame.clone(), &caller);
        assert_eq!(queued.into_frame(), Some(frame.clone()));

        let queued = QueuedFrame::for_caller(frame.clone(), &caller);
        drop(caller);
        assert_eq!(queued.into_frame(), None);

        assert_eq!(QueuedFrame::from(frame.clone()).into_frame(), Some(frame));
    }

    fn results(
        header_code: AdsReturnCode,
        payload: &[u8],
    ) -> Vec<Result<AdsNotificationHandle, AdsReturnCode>> {
        let address = "1.2.3.4.1.1:851".parse().unwrap();
        let header = AdsHeader::new(
            address,
            address,
            AdsCommand::AdsReadWrite,
            StateFlag::tcp_ads_response(),
            payload.len() as u32,
            header_code,
            1,
        );
        sum_add_notification_results(&header, payload)
    }

    #[test]
    fn each_item_of_a_sum_add_notification_has_its_own_result() {
        let refused = AdsReturnCode::AdsErrDeviceInvalidOffset;
        let data = [
            &AdsReturnCode::Ok.to_bytes()[..],
            &5u32.to_le_bytes(),
            &refused.to_bytes(),
            &0u32.to_le_bytes(),
        ]
        .concat();
        let ok = AdsReturnCode::Ok.to_bytes();
        let payload = [&ok[..], &(data.len() as u32).to_le_bytes(), &data].concat();

        assert_eq!(
            results(AdsReturnCode::Ok, &payload),
            [Ok(AdsNotificationHandle::new(5)), Err(refused)]
        );
        // An error in the header is about the whole request.
        assert!(results(AdsReturnCode::ErrTargetPortNotFound, &payload).is_empty());
    }

    #[test]
    fn a_failed_or_broken_reply_has_no_results() {
        let failed = AdsReturnCode::AdsErrDeviceSrvNotSupp.to_bytes();
        let payload = [&failed[..], &0u32.to_le_bytes()].concat();
        assert!(results(AdsReturnCode::Ok, &payload).is_empty());
        assert!(results(AdsReturnCode::Ok, &[1, 2]).is_empty());
    }
}
