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
