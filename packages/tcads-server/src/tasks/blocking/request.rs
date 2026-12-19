use crate::tasks::blocking::responder::Responder;
use tcads_core::protocol::{
    AdsReadDeviceInfoResponse, AdsReadResponseOwned, AdsReadStateResponse,
    AdsReadWriteResponseOwned, AdsWriteControlResponse, AdsWriteResponse, RouterState,
};
use tcads_core::{AdsState, DeviceState, IndexGroup, IndexOffset};

/// A request received by a server device, or a change in the router's state.
///
/// Every ADS request carries a [`Responder`] that answers it. Answer with `ok` or `err`. A
/// responder that is dropped without an answer replies `AdsErrDeviceAborted`, so a request
/// that falls into a `_ => {}` arm still gets an answer.
///
/// Requests with a body carry its fields before the responder. Requests without a body
/// (device info, state) carry only the responder.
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
///         AdsRequest::Read(group, offset, length, resp) if group == IndexGroup::new(0x4020) => {
///             let start = u32::from(offset) as usize;
///             match memory.get(start..start + length as usize) {
///                 Some(bytes) => resp.ok(bytes)?,
///                 None => resp.err(AdsReturnCode::AdsErrDeviceInvalidSize)?,
///             }
///         }
///         AdsRequest::Write(group, offset, data, resp) if group == IndexGroup::new(0x4020) => {
///             let start = u32::from(offset) as usize;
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
    Read(
        IndexGroup,
        IndexOffset,
        /// Length of data to read, usually the size of the client's buffer.
        u32,
        Responder<AdsReadResponseOwned>,
    ),
    /// ADS Write: the client sends data to an index group and offset.
    Write(
        IndexGroup,
        IndexOffset,
        /// The data to write. Its length is the length the client declared.
        Vec<u8>,
        Responder<AdsWriteResponse>,
    ),
    /// ADS Read Write: the client sends data and asks for data back in one round trip. Used
    /// for symbol handles (`0xF003`), Sum commands (`0xF080`–`0xF082`) and similar.
    ReadWrite(
        IndexGroup,
        IndexOffset,
        /// Length of data to read, usually the size of the client's buffer.
        u32,
        /// The data the client sent. Its length is the write length the client declared.
        Vec<u8>,
        Responder<AdsReadWriteResponseOwned>,
    ),
    /// ADS Read State: the client asks for this device's ADS state and device state.
    ReadState(Responder<AdsReadStateResponse>),
    /// ADS Write Control: the client asks this device to change its ADS state and device
    /// state.
    WriteControl(
        /// The ADS state the client asks for.
        AdsState,
        /// The device state the client asks for.
        DeviceState,
        /// Optional extra data. Usually empty.
        Vec<u8>,
        Responder<AdsWriteControlResponse>,
    ),
    /// ADS Add Device Notification. Not produced yet: the reader answers it with
    /// `AdsErrDeviceSrvNotSupp`.
    AddNotification,
    /// ADS Delete Device Notification. Not produced yet: the reader answers it with
    /// `AdsErrDeviceSrvNotSupp`.
    DeleteNotification,
}
