use super::error::AdsRouterInfoError;

/// Memory use and registrations of the AMS router, returned by a
/// [`ROUTER_SYSTEM_INFO`](super::IndexGroup::ROUTER_SYSTEM_INFO) /
/// [`ROUTER_STATUS`](super::IndexOffset::ROUTER_STATUS) read.
///
/// # Wire Format
///
/// The router answers with one of two layouts, picked by the read length. The short one can't
/// report more than 4 GiB of memory.
///
/// | Offset (long) | Offset (short) | Size  | Field              |
/// |---------------|----------------|-------|--------------------|
/// | 0             | 0              | 8 / 4 | `max_memory`       |
/// | 8             | 4              | 8 / 4 | `available_memory` |
/// | 16            | 8              | 4     | `ports`            |
/// | 20            | 12             | 4     | `drivers`          |
/// | 24            | 16             | 4     | `transports`       |
/// | 28            | 20             | 4     | `debug_window`     |
/// | 32            | 24             | 4     | `mailbox_size`     |
/// | 36            | 28             | 4     | `mailbox_used`     |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsRouterInfo {
    max_memory: u64,
    available_memory: u64,
    ports: u32,
    drivers: u32,
    transports: u32,
    debug_window: bool,
    mailbox_size: u32,
    mailbox_used: u32,
}

impl AdsRouterInfo {
    /// Wire length of the layout with 64-bit memory sizes.
    pub const LENGTH: usize = 40;

    /// Wire length of the layout with 32-bit memory sizes.
    pub const LENGTH_32: usize = 32;

    /// Returns the size of the router memory in bytes.
    pub fn max_memory(&self) -> u64 {
        self.max_memory
    }

    /// Returns the free router memory in bytes.
    pub fn available_memory(&self) -> u64 {
        self.available_memory
    }

    /// Returns the number of registered ports.
    pub fn ports(&self) -> u32 {
        self.ports
    }

    /// Returns the number of registered drivers.
    pub fn drivers(&self) -> u32 {
        self.drivers
    }

    /// Returns the number of registered transports, i.e. connections to other routers.
    pub fn transports(&self) -> u32 {
        self.transports
    }

    /// Returns `true` if the router's debug window is open.
    pub fn debug_window(&self) -> bool {
        self.debug_window
    }

    /// Returns the number of entries that fit in the router's mailbox.
    pub fn mailbox_size(&self) -> u32 {
        self.mailbox_size
    }

    /// Returns the number of mailbox entries in use.
    pub fn mailbox_used(&self) -> u32 {
        self.mailbox_used
    }

    /// Tries to parse an [`AdsRouterInfo`] from a byte slice in either layout.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsRouterInfoError> {
        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let u64_at = |i: usize| u64::from(u32_at(i)) | u64::from(u32_at(i + 4)) << 32;

        let (max_memory, available_memory, rest) = match data.len() {
            Self::LENGTH => (u64_at(0), u64_at(8), 16),
            Self::LENGTH_32 => (u32_at(0).into(), u32_at(4).into(), 8),
            got => {
                return Err(AdsRouterInfoError::UnexpectedLength {
                    expected: Self::LENGTH,
                    got,
                });
            }
        };

        Ok(Self {
            max_memory,
            available_memory,
            ports: u32_at(rest),
            drivers: u32_at(rest + 4),
            transports: u32_at(rest + 8),
            debug_window: u32_at(rest + 12) != 0,
            mailbox_size: u32_at(rest + 16),
            mailbox_used: u32_at(rest + 20),
        })
    }
}

impl TryFrom<&[u8]> for AdsRouterInfo {
    type Error = AdsRouterInfoError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counters() -> Vec<u8> {
        [46u32, 4, 2, 1, 80, 3]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect()
    }

    #[test]
    fn decodes_long_layout() {
        let mut data = 0x2_0000_0000u64.to_le_bytes().to_vec();
        data.extend_from_slice(&0x1_0000_0001u64.to_le_bytes());
        data.extend(counters());

        let info = AdsRouterInfo::try_from_slice(&data).unwrap();

        assert_eq!(info.max_memory(), 0x2_0000_0000);
        assert_eq!(info.available_memory(), 0x1_0000_0001);
        assert_eq!(info.ports(), 46);
        assert_eq!(info.drivers(), 4);
        assert_eq!(info.transports(), 2);
        assert!(info.debug_window());
        assert_eq!(info.mailbox_size(), 80);
        assert_eq!(info.mailbox_used(), 3);
    }

    #[test]
    fn decodes_short_layout() {
        let mut data = 1000u32.to_le_bytes().to_vec();
        data.extend_from_slice(&900u32.to_le_bytes());
        data.extend(counters());

        let info = AdsRouterInfo::try_from_slice(&data).unwrap();

        assert_eq!(info.max_memory(), 1000);
        assert_eq!(info.available_memory(), 900);
        assert_eq!(info.ports(), 46);
        assert_eq!(info.mailbox_used(), 3);
    }

    #[test]
    fn rejects_wrong_length() {
        let err = AdsRouterInfo::try_from_slice(&[0u8; 36]).unwrap_err();
        assert!(matches!(
            err,
            AdsRouterInfoError::UnexpectedLength {
                expected: 40,
                got: 36
            }
        ));
    }
}
