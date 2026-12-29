use crate::ams::AmsNetId;

/// A device of the TwinCAT I/O configuration, e.g. an EtherCAT master.
///
/// Put together from the [`IO_DEVICE_NAME`](super::IndexOffset::IO_DEVICE_NAME),
/// [`IO_DEVICE_NET_ID`](super::IndexOffset::IO_DEVICE_NET_ID), and
/// [`IO_DEVICE_TYPE`](super::IndexOffset::IO_DEVICE_TYPE) reads of one device.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsIoDevice {
    id: u16,
    name: String,
    net_id: AmsNetId,
    device_type: u16,
}

impl AdsIoDevice {
    /// Creates a new [`AdsIoDevice`].
    pub fn new(id: u16, name: impl Into<String>, net_id: AmsNetId, device_type: u16) -> Self {
        Self {
            id,
            name: name.into(),
            net_id,
            device_type,
        }
    }

    /// Returns the ID of the device in the I/O configuration.
    pub fn id(&self) -> u16 {
        self.id
    }

    /// Returns the name of the device.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the AMS Net ID of the device. An EtherCAT master is reached under it.
    pub fn net_id(&self) -> AmsNetId {
        self.net_id
    }

    /// Returns the raw type of the device.
    pub fn device_type(&self) -> u16 {
        self.device_type
    }
}
