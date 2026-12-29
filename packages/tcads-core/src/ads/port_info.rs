use super::error::{AdsPortInfoError, AdsRemoteInfoError};
use super::port_flags::AdsPortFlags;
use super::string::c_string;
use crate::ams::{AmsNetId, AmsPort};

/// A port registered on the AMS router, returned by a
/// [`ROUTER_PORTS`](super::IndexGroup::ROUTER_PORTS) read.
///
/// # Wire Format
///
/// | Offset | Size | Field        |
/// |--------|------|--------------|
/// | 0      | 4    | `is_fixed`   |
/// | 4      | 2    | `port`       |
/// | 6      | 2    | `queue_size` |
/// | 8      | 4    | `port_type`  |
/// | 12     | 4    | `flags`      |
/// | 16     | 32   | `name`       |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsPortInfo {
    is_fixed: bool,
    port: AmsPort,
    queue_size: u16,
    port_type: AdsPortType,
    flags: AdsPortFlags,
    name: String,
}

impl AdsPortInfo {
    /// Wire length of an [`AdsPortInfo`] in bytes.
    pub const LENGTH: usize = 48;

    /// Returns `true` if the port number is fixed, `false` if the router assigned it.
    pub fn is_fixed(&self) -> bool {
        self.is_fixed
    }

    /// Returns the port number.
    pub fn port(&self) -> AmsPort {
        self.port
    }

    /// Returns the size of the port's queue.
    pub fn queue_size(&self) -> u16 {
        self.queue_size
    }

    /// Returns what kind of port this is.
    pub fn port_type(&self) -> AdsPortType {
        self.port_type
    }

    /// Returns the port's attributes.
    pub fn flags(&self) -> AdsPortFlags {
        self.flags
    }

    /// Returns the name the port was registered with. It can be empty.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Tries to parse a single [`AdsPortInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsPortInfoError> {
        if data.len() != Self::LENGTH {
            return Err(AdsPortInfoError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        Ok(Self {
            is_fixed: data[0..4] != [0; 4],
            port: AmsPort::from_bytes([data[4], data[5]]),
            queue_size: u16::from_le_bytes([data[6], data[7]]),
            port_type: u32::from_le_bytes([data[8], data[9], data[10], data[11]]).into(),
            flags: AdsPortFlags::from_bytes([data[12], data[13], data[14], data[15]]),
            name: c_string(&data[16..48]),
        })
    }
}

impl TryFrom<&[u8]> for AdsPortInfo {
    type Error = AdsPortInfoError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// Another Net ID the AMS router delivers to, returned by a
/// [`ROUTER_REMOTES`](super::IndexGroup::ROUTER_REMOTES) read. This is the router of another
/// target, or an I/O device with a Net ID of its own, such as an EtherCAT master.
///
/// # Wire Format
///
/// | Offset | Size | Field                                                 |
/// |--------|------|-------------------------------------------------------|
/// | 0      | 48   | `port`, the [`AdsPortInfo`] that carries the traffic  |
/// | 48     | 4    | reserved                                              |
/// | 52     | 6    | `net_id`                                              |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsRemoteInfo {
    port: AdsPortInfo,
    net_id: AmsNetId,
}

impl AdsRemoteInfo {
    /// Wire length of an [`AdsRemoteInfo`] in bytes.
    pub const LENGTH: usize = AdsPortInfo::LENGTH + 10;

    /// Returns the name of the route or device.
    pub fn name(&self) -> &str {
        self.port.name()
    }

    /// Returns the AMS Net ID of the remote.
    pub fn net_id(&self) -> AmsNetId {
        self.net_id
    }

    /// Returns the local port that carries the traffic. Several remotes can share one.
    pub fn port(&self) -> &AdsPortInfo {
        &self.port
    }

    /// Tries to parse a single [`AdsRemoteInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsRemoteInfoError> {
        if data.len() != Self::LENGTH {
            return Err(AdsRemoteInfoError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        Ok(Self {
            port: AdsPortInfo::try_from_slice(&data[..AdsPortInfo::LENGTH])?,
            net_id: AmsNetId::new(data[52], data[53], data[54], data[55], data[56], data[57]),
        })
    }
}

impl TryFrom<&[u8]> for AdsRemoteInfo {
    type Error = AdsRemoteInfoError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// What kind of port an [`AdsPortInfo`] describes.
///
/// The `Interface` variants are ports registered through a TcCOM interface.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum AdsPortType {
    /// The router itself. TwinCAT 3 reports its router as [`R0Control`](Self::R0Control).
    Router,
    /// A user-mode program.
    R3,
    /// A Ring 0 control port.
    R0Control,
    /// A real-time task.
    R0Task,
    /// A Ring 0 I/O port.
    R0Io,
    /// A connection to another router or an I/O device.
    Transport,
    R3Interface,
    R0ControlInterface,
    R0TaskInterface,
    R0IoInterface,
    /// A Ring 0 port served at passive level.
    R0Passive,
    R0PassiveInterface,
    /// Access to an EtherCAT master over MQTT.
    EtherCatMqtt,
    /// A connection of a user-mode runtime.
    TransportUserMode,
    /// An internal connection of a user-mode runtime.
    TransportUserModeInternal,
    TransportInterface,
    /// A port type not defined in the library.
    Unknown(u32),
}

impl AdsPortType {
    /// Wire size in bytes.
    pub const LENGTH: usize = 4;
}

impl From<u32> for AdsPortType {
    fn from(value: u32) -> Self {
        match value {
            0x00 => Self::Router,
            0x01 => Self::R3,
            0x02 => Self::R0Control,
            0x03 => Self::R0Task,
            0x04 => Self::R0Io,
            0x05 => Self::Transport,
            0x06 => Self::R3Interface,
            0x07 => Self::R0ControlInterface,
            0x08 => Self::R0TaskInterface,
            0x09 => Self::R0IoInterface,
            0x0A => Self::R0Passive,
            0x0B => Self::R0PassiveInterface,
            0x0C => Self::EtherCatMqtt,
            0x0D => Self::TransportUserMode,
            0x0E => Self::TransportUserModeInternal,
            0x10 => Self::TransportInterface,
            n => Self::Unknown(n),
        }
    }
}

impl From<AdsPortType> for u32 {
    fn from(value: AdsPortType) -> Self {
        match value {
            AdsPortType::Router => 0x00,
            AdsPortType::R3 => 0x01,
            AdsPortType::R0Control => 0x02,
            AdsPortType::R0Task => 0x03,
            AdsPortType::R0Io => 0x04,
            AdsPortType::Transport => 0x05,
            AdsPortType::R3Interface => 0x06,
            AdsPortType::R0ControlInterface => 0x07,
            AdsPortType::R0TaskInterface => 0x08,
            AdsPortType::R0IoInterface => 0x09,
            AdsPortType::R0Passive => 0x0A,
            AdsPortType::R0PassiveInterface => 0x0B,
            AdsPortType::EtherCatMqtt => 0x0C,
            AdsPortType::TransportUserMode => 0x0D,
            AdsPortType::TransportUserModeInternal => 0x0E,
            AdsPortType::TransportInterface => 0x10,
            AdsPortType::Unknown(n) => n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port_bytes() -> Vec<u8> {
        let mut data = 1u32.to_le_bytes().to_vec();
        data.extend_from_slice(&851u16.to_le_bytes());
        data.extend_from_slice(&80u16.to_le_bytes());
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(b"Port_851\0left over");
        data.resize(AdsPortInfo::LENGTH, 0);
        data
    }

    #[test]
    fn decodes_port() {
        let info = AdsPortInfo::try_from_slice(&port_bytes()).unwrap();

        assert!(info.is_fixed());
        assert_eq!(info.port(), AmsPort::TC3_PLC_RUNTIME_1);
        assert_eq!(info.queue_size(), 80);
        assert_eq!(info.port_type(), AdsPortType::R0TaskInterface);
        assert_eq!(info.flags(), AdsPortFlags::ADS | AdsPortFlags::SERVER);
        assert_eq!(info.name(), "Port_851");
    }

    #[test]
    fn decodes_remote() {
        let mut data = port_bytes();
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&[10, 0, 0, 2, 1, 1]);

        let info = AdsRemoteInfo::try_from_slice(&data).unwrap();

        assert_eq!(info.name(), "Port_851");
        assert_eq!(info.net_id(), AmsNetId::new(10, 0, 0, 2, 1, 1));
        assert_eq!(info.port().queue_size(), 80);
    }

    #[test]
    fn rejects_wrong_length() {
        assert!(AdsPortInfo::try_from_slice(&[0; 47]).is_err());
        assert!(AdsRemoteInfo::try_from_slice(&[0; 57]).is_err());
    }

    #[test]
    fn port_type_roundtrips() {
        for raw in 0..=0x11 {
            assert_eq!(u32::from(AdsPortType::from(raw)), raw);
        }
        assert_eq!(AdsPortType::from(0x0F), AdsPortType::Unknown(0x0F));
    }
}
