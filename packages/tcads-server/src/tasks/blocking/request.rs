use crate::tasks::blocking::responder::Responder;
use tcads_core::protocol::{
    AdsAddDeviceNotificationResponse, AdsReadDeviceInfoResponse, AdsReadResponseOwned,
    AdsReadStateResponse, AdsReadWriteResponseOwned, AdsWriteControlResponse, AdsWriteResponse,
    RouterState,
};
use tcads_core::{
    AdsNotificationAttrib, AdsNotificationHandle, AdsState, AmsAddr, DeviceState, IndexGroup,
    IndexOffset,
};

/// A request received by a server device, or an event: a change in the router's state, or the
/// end of a subscription.
///
/// Every ADS request carries a [`Responder`] that answers it. Answer with `ok` or `err`. A
/// responder that is dropped without an answer replies `AdsErrDeviceAborted`, so a request
/// that falls into a `_ => {}` arm still gets an answer.
///
/// Requests with a body have named fields, the same names as the accessors on the matching
/// `tcads-core` request, ending with `responder`. Requests without a body (device info, state)
/// carry only the responder. Skip fields you do not need with `..`, and rename the responder in
/// the pattern if you want it shorter.
///
/// # Example
///
/// ```no_run
/// use tcads_core::{AdsReturnCode, IndexGroup};
/// use tcads_server::devices::blocking::AdsDevice;
/// use tcads_server::tasks::blocking::AdsRequest;
///
/// let server = AdsDevice::bind(26777, None)?;
/// let mut memory = vec![0u8; 64];
///
/// for request in server.incoming() {
///     match request {
///         AdsRequest::Read { index_group, index_offset, length, responder: resp }
///             if index_group == IndexGroup::new(0x4020) =>
///         {
///             let start = u32::from(index_offset) as usize;
///             match memory.get(start..start + length as usize) {
///                 Some(bytes) => resp.ok(bytes)?,
///                 None => resp.err(AdsReturnCode::AdsErrDeviceInvalidSize)?,
///             }
///         }
///         AdsRequest::Write { index_group, index_offset, data, responder: resp }
///             if index_group == IndexGroup::new(0x4020) =>
///         {
///             let start = u32::from(index_offset) as usize;
///             match memory.get_mut(start..start + data.len()) {
///                 Some(bytes) => {
///                     bytes.copy_from_slice(&data);
///                     resp.ok()?
///                 }
///                 None => resp.err(AdsReturnCode::AdsErrDeviceInvalidSize)?,
///             }
///         }
///         _ => {}
///     }
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum AdsRequest {
    /// The AMS router changed state, for example when TwinCAT switches between Config and Run
    /// mode. Not a request: nothing to answer.
    RouterState(RouterState),
    /// ADS Read Device Info: the client asks for this device's name and version.
    ReadDeviceInfo(Responder<AdsReadDeviceInfoResponse>),
    /// ADS Read: the client asks for data from an index group and offset.
    Read {
        index_group: IndexGroup,
        index_offset: IndexOffset,
        /// Length of data to read, usually the size of the client's buffer.
        length: u32,
        responder: Responder<AdsReadResponseOwned>,
    },
    /// ADS Write: the client sends data to an index group and offset.
    Write {
        index_group: IndexGroup,
        index_offset: IndexOffset,
        /// The data to write. Its length is the length the client declared.
        data: Vec<u8>,
        responder: Responder<AdsWriteResponse>,
    },
    /// ADS Read Write: the client sends data and asks for data back in one round trip. Used
    /// for symbol handles (`0xF003`), Sum commands (`0xF080`–`0xF082`) and similar.
    ReadWrite {
        index_group: IndexGroup,
        index_offset: IndexOffset,
        /// Length of data to read, usually the size of the client's buffer.
        read_length: u32,
        /// The data the client sent. Its length is the write length the client declared.
        data: Vec<u8>,
        responder: Responder<AdsReadWriteResponseOwned>,
    },
    /// ADS Read State: the client asks for this device's ADS state and device state.
    ReadState(Responder<AdsReadStateResponse>),
    /// ADS Write Control: the client asks this device to change its ADS state and device
    /// state.
    WriteControl {
        /// The ADS state the client asks for.
        ads_state: AdsState,
        /// The device state the client asks for.
        device_state: DeviceState,
        /// Optional extra data. Usually empty.
        data: Vec<u8>,
        responder: Responder<AdsWriteControlResponse>,
    },
    /// ADS Add Device Notification: the client subscribes to data at an index group and offset.
    /// Answering with `ok` returns the [`Notifier`](super::Notifier) that sends the samples.
    AddNotification {
        index_group: IndexGroup,
        index_offset: IndexOffset,
        /// How much data the client expects, and when it wants it.
        attributes: AdsNotificationAttrib,
        responder: Responder<AdsAddDeviceNotificationResponse>,
    },
    /// A subscription ended because its client unsubscribed or is gone. Not a request: the
    /// client already has its answer.
    ///
    /// Drop the [`Notifier`](super::Notifier) with this handle. Subscriptions you end yourself,
    /// and those ended by a shutdown, are not reported.
    NotificationClosed {
        handle: AdsNotificationHandle,
        client: AmsAddr,
    },
}

impl AdsRequest {
    /// Whether this is still worth handing to the user. `false` for a request that was aborted
    /// while it waited in the queue, because its client was already told it failed.
    pub(crate) fn is_live(&self) -> bool {
        match self {
            Self::ReadDeviceInfo(responder) => responder.is_pending(),
            Self::Read { responder, .. } => responder.is_pending(),
            Self::Write { responder, .. } => responder.is_pending(),
            Self::ReadWrite { responder, .. } => responder.is_pending(),
            Self::ReadState(responder) => responder.is_pending(),
            Self::WriteControl { responder, .. } => responder.is_pending(),
            Self::AddNotification { responder, .. } => responder.is_pending(),
            // Nothing to answer, so nothing to abort.
            Self::RouterState(_) | Self::NotificationClosed { .. } => true,
        }
    }
}
