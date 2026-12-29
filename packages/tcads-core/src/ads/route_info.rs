use super::error::AdsRouteInfoError;
use super::string::c_string;
use crate::ams::AmsNetId;
use bitflags::bitflags;
use std::fmt;
use std::time::Duration;

/// A route configured on the target, returned by a
/// [`SYSTEM_SERVICE_ENUM_REMOTE`](super::IndexGroup::SYSTEM_SERVICE_ENUM_REMOTE) read.
///
/// # Wire Format
///
/// | Offset | Size | Field          | Description                                   |
/// |--------|------|----------------|-----------------------------------------------|
/// | 0      | 6    | `net_id`       | [`AmsNetId`]                                  |
/// | 6      | 2    | `transport`    | [`AdsTransportType`]                          |
/// | 8      | 4    | `flags`        | [`AdsRouteFlags`]                             |
/// | 12     | 4    | `timeout`      | Milliseconds                                  |
/// | 16     | 4    | `max_fragment` | Largest fragment, `0` if not limited          |
/// | 20     | 12   |                | Reserved                                      |
/// | 32     | 4    |                | Length of `address`, with its null terminator |
/// | 36     | 4    |                | Length of `name`, with its null terminator    |
/// | 40     | 4    |                | Length of the additional Net IDs              |
/// | 44     | dyn  | `address`      | Null-terminated string                        |
/// | dyn    | dyn  | `name`         | Null-terminated string                        |
///
/// Additional Net IDs and TLS or MQTT settings can follow. They are not decoded.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsRouteInfo {
    net_id: AmsNetId,
    transport: AdsTransportType,
    flags: AdsRouteFlags,
    timeout: Duration,
    max_fragment: u32,
    address: String,
    name: String,
}

impl AdsRouteInfo {
    /// Length of the part before the strings in bytes.
    pub const MIN_LENGTH: usize = 44;

    /// Returns the AMS Net ID of the remote target.
    pub fn net_id(&self) -> AmsNetId {
        self.net_id
    }

    /// Returns how the remote target is reached.
    pub fn transport(&self) -> AdsTransportType {
        self.transport
    }

    /// Returns the options of the route.
    pub fn flags(&self) -> AdsRouteFlags {
        self.flags
    }

    /// Returns the timeout of the route.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Returns the largest fragment in bytes, `0` if not limited.
    pub fn max_fragment(&self) -> u32 {
        self.max_fragment
    }

    /// Returns the IP address or host name of the remote target.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Returns the name of the route.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Tries to parse an [`AdsRouteInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsRouteInfoError> {
        let too_short = |expected| AdsRouteInfoError::TooShort {
            expected,
            got: data.len(),
        };

        if data.len() < Self::MIN_LENGTH {
            return Err(too_short(Self::MIN_LENGTH));
        }

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);

        let strings = &data[Self::MIN_LENGTH..];
        let (address_len, name_len) = (u32_at(32) as usize, u32_at(36) as usize);
        let strings_len = address_len.saturating_add(name_len);
        let strings = strings
            .get(..strings_len)
            .ok_or_else(|| too_short(strings_len.saturating_add(Self::MIN_LENGTH)))?;
        let (address, name) = strings.split_at(address_len);

        Ok(Self {
            net_id: AmsNetId::new(data[0], data[1], data[2], data[3], data[4], data[5]),
            transport: u16::from_le_bytes([data[6], data[7]]).into(),
            flags: AdsRouteFlags::from_bits_retain(u32_at(8)),
            timeout: Duration::from_millis(u32_at(12).into()),
            max_fragment: u32_at(16),
            address: c_string(address),
            name: c_string(name),
        })
    }
}

impl TryFrom<&[u8]> for AdsRouteInfo {
    type Error = AdsRouteInfoError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// How a route reaches the remote target.
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum AdsTransportType {
    None,
    TcpIp,
    /// Beckhoff II/O Lightbus.
    Lightbus,
    ProfibusDp,
    PciIsaBus,
    AdsUdp,
    FatpUdp,
    ComPort,
    Usb,
    CanOpen,
    DeviceNet,
    Ssb,
    Soap,
    EtherCat,
    Mqtt,
    /// A transport not defined in the library.
    Unknown(u16),
}

impl AdsTransportType {
    /// Wire size in bytes.
    pub const LENGTH: usize = 2;
}

impl From<u16> for AdsTransportType {
    fn from(value: u16) -> Self {
        match value {
            0 => Self::None,
            1 => Self::TcpIp,
            2 => Self::Lightbus,
            3 => Self::ProfibusDp,
            4 => Self::PciIsaBus,
            5 => Self::AdsUdp,
            6 => Self::FatpUdp,
            7 => Self::ComPort,
            8 => Self::Usb,
            9 => Self::CanOpen,
            10 => Self::DeviceNet,
            11 => Self::Ssb,
            12 => Self::Soap,
            13 => Self::EtherCat,
            14 => Self::Mqtt,
            n => Self::Unknown(n),
        }
    }
}

impl From<AdsTransportType> for u16 {
    fn from(value: AdsTransportType) -> Self {
        match value {
            AdsTransportType::None => 0,
            AdsTransportType::TcpIp => 1,
            AdsTransportType::Lightbus => 2,
            AdsTransportType::ProfibusDp => 3,
            AdsTransportType::PciIsaBus => 4,
            AdsTransportType::AdsUdp => 5,
            AdsTransportType::FatpUdp => 6,
            AdsTransportType::ComPort => 7,
            AdsTransportType::Usb => 8,
            AdsTransportType::CanOpen => 9,
            AdsTransportType::DeviceNet => 10,
            AdsTransportType::Ssb => 11,
            AdsTransportType::Soap => 12,
            AdsTransportType::EtherCat => 13,
            AdsTransportType::Mqtt => 14,
            AdsTransportType::Unknown(n) => n,
        }
    }
}

bitflags! {
    /// Options of a route. See [`AdsRouteInfo`].
    #[derive(
        serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default,
    )]
    #[repr(transparent)]
    pub struct AdsRouteFlags: u32 {
        /// The route is gone after a restart.
        const TEMPORARY = 1 << 0;
        /// The address is a host name instead of an IP address.
        const DYNAMIC = 1 << 1;
        /// An existing route is not replaced.
        const NO_OVERRIDE = 1 << 2;
        /// The route uses Secure ADS (TLS).
        const TLS = 1 << 3;
        /// The route is stored in a file of its own.
        const OWN_FILE = 1 << 4;
        /// The IP address is used instead of the host name.
        const IP_ADDRESS = 1 << 5;
        /// The route was added through UDP discovery.
        const FROM_UDP_DISCOVERY = 1 << 6;
        /// Only responses, notification requests, and state reads are let in.
        const UNIDIRECTIONAL = 1 << 7;
        /// The remote target is known under another Net ID (AMS NAT).
        const REMOTE_NET_ID = 1 << 8;
        /// The route uses ADS over MQTT.
        const MQTT = 1 << 9;
    }
}

impl fmt::Display for AdsRouteFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("None")
        } else {
            bitflags::parser::to_writer(self, f)
        }
    }
}

impl fmt::Debug for AdsRouteFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple(stringify!(AdsRouteFlags))
            .field(&format_args!("{:#010X}", self.bits()))
            .field(&format_args!("{}", self))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut data = vec![10, 0, 0, 2, 1, 1];
        data.extend_from_slice(&1u16.to_le_bytes());
        for n in [8u32, 60_000, 0, 0, 0, 0, 9, 6, 0] {
            data.extend_from_slice(&n.to_le_bytes());
        }
        data.extend_from_slice(b"10.0.0.2\0CX-01\0");
        data
    }

    #[test]
    fn decodes_all_fields() {
        let route = AdsRouteInfo::try_from_slice(&sample()).unwrap();

        assert_eq!(route.net_id(), AmsNetId::new(10, 0, 0, 2, 1, 1));
        assert_eq!(route.transport(), AdsTransportType::TcpIp);
        assert_eq!(route.flags(), AdsRouteFlags::TLS);
        assert_eq!(route.timeout(), Duration::from_secs(60));
        assert_eq!(route.max_fragment(), 0);
        assert_eq!(route.address(), "10.0.0.2");
        assert_eq!(route.name(), "CX-01");
    }

    #[test]
    fn rejects_cut_off_strings() {
        let data = sample();
        assert_eq!(
            AdsRouteInfo::try_from_slice(&data[..data.len() - 1]),
            Err(AdsRouteInfoError::TooShort {
                expected: 59,
                got: 58
            })
        );
    }

    #[test]
    fn rejects_huge_string_lengths() {
        let mut data = sample();
        data[32..40].fill(0xFF);
        assert!(AdsRouteInfo::try_from_slice(&data).is_err());
        assert!(AdsRouteInfo::try_from_slice(&[]).is_err());
    }

    #[test]
    fn transport_roundtrips() {
        for raw in 0..=15 {
            assert_eq!(u16::from(AdsTransportType::from(raw)), raw);
        }
    }
}
