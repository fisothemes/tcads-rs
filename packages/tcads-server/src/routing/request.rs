use super::types::Types;
use std::sync::Arc;
use tcads_core::{AdsNotificationAttrib, AdsState, AmsAddr, DeviceState, IndexGroup, IndexOffset};

/// What a client asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Operation {
    /// The client reads data.
    Read,
    /// The client writes data.
    Write,
    /// The client sends data and gets data back.
    ReadWrite,
    /// The client subscribes to data.
    Subscribe,
    /// The client asks for the name and the version of this device.
    ReadDeviceInfo,
    /// The client asks for the ADS state and the device state.
    ReadState,
    /// The client asks to change the ADS state and the device state.
    WriteControl,
}

/// A request from a client, as the arguments of a handler see it.
///
/// A part of a sum command is a request of its own.
#[derive(Debug, Clone)]
pub struct Request {
    pub(super) operation: Operation,
    pub(super) client: AmsAddr,
    pub(super) server: AmsAddr,
    pub(super) address: Option<(IndexGroup, IndexOffset)>,
    pub(super) length: Option<u32>,
    pub(super) attributes: Option<AdsNotificationAttrib>,
    pub(super) state: Option<(AdsState, DeviceState)>,
    pub(super) data: Vec<u8>,
    pub(super) types: Arc<Types>,
    /// A part of a sum read. Only the error for an unknown index group is different.
    pub(super) is_in_sum_read: bool,
}

impl Request {
    /// What the client asks for.
    pub fn operation(&self) -> Operation {
        self.operation
    }

    /// The client that sent the request.
    pub fn client(&self) -> AmsAddr {
        self.client
    }

    /// The address of this server.
    pub fn server(&self) -> AmsAddr {
        self.server
    }

    /// The index group. `None` if the client asks for the name or the state, or changes the state.
    pub fn index_group(&self) -> Option<IndexGroup> {
        self.address.map(|(group, _)| group)
    }

    /// The index offset. `None` if the client asks for the name or the state, or changes the state.
    pub fn index_offset(&self) -> Option<IndexOffset> {
        self.address.map(|(_, offset)| offset)
    }

    /// How many bytes the client wants to get, for a subscription in each sample. `None` if the client
    /// only writes.
    pub fn length(&self) -> Option<u32> {
        self.length
    }

    /// When and how often the client wants a sample. `None` for everything but
    /// [`Subscribe`](Operation::Subscribe).
    pub fn attributes(&self) -> Option<&AdsNotificationAttrib> {
        self.attributes.as_ref()
    }

    /// The ADS state and the device state that the client asks for. `None` for everything but
    /// [`WriteControl`](Operation::WriteControl).
    pub fn requested_state(&self) -> Option<(AdsState, DeviceState)> {
        self.state
    }

    /// The bytes that the client sent. Empty if it sent none.
    pub fn data(&self) -> &[u8] {
        &self.data
    }
}
