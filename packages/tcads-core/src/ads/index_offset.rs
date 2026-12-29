/// The offset of an [`IndexGroup`](crate::IndexGroup).
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct IndexOffset(u32);

impl IndexOffset {
    /// Wire length of an index offset in bytes.
    pub const LENGTH: usize = 4;

    /// An index offset of zero.
    pub const ZERO: Self = Self(0);

    /// System logger offset.
    pub const SYSTEM_LOGGER: Self = Self(0xFFFF);

    /// Base byte offset for [`IndexGroup::IO_IMAGE_INPUT_BYTES`](super::IndexGroup::IO_IMAGE_INPUT_BYTES) (`%I` field).
    /// Valid offsets start at `0x0001F400`. (`0x0001F400`)
    pub const IO_IMAGE_INPUT_BASE: Self = Self(0x0001_F400);
    /// Base bit-address offset for [`IndexGroup::IO_IMAGE_INPUT_BITS`](super::IndexGroup::IO_IMAGE_INPUT_BITS) (`%IX` field).
    /// Bit address = `IO_IMAGE_INPUT_BIT_BASE + byte_offset * 8 + bit_number`. (`0x000FA000`)
    pub const IO_IMAGE_INPUT_BIT_BASE: Self = Self(0x000F_A000);
    /// Base byte offset for [`IndexGroup::IO_IMAGE_OUTPUT_BYTES`](super::IndexGroup::IO_IMAGE_OUTPUT_BYTES) (`%Q` field).
    /// Valid offsets start at `0x0003E800`. (`0x0003E800`)
    pub const IO_IMAGE_OUTPUT_BASE: Self = Self(0x0003_E800);
    /// Base bit-address offset for [`IndexGroup::IO_IMAGE_OUTPUT_BITS`](super::IndexGroup::IO_IMAGE_OUTPUT_BITS) (`%QX` field).
    /// Bit address = `IO_IMAGE_OUTPUT_BIT_BASE + byte_offset * 8 + bit_number`. (`0x001F4000`)
    pub const IO_IMAGE_OUTPUT_BIT_BASE: Self = Self(0x001F_4000);

    /// Registry enumeration flag for listing subkeys. (`0x00000000`)
    pub const SYSTEM_SERVICE_REG_ENUM_KEYS: Self = Self(0x0000_0000);
    /// Registry enumeration flag for listing values with their type and data. (`0xC0000000`)
    pub const SYSTEM_SERVICE_REG_ENUM_VALUE_VTD: Self = Self(0xC000_0000);
    /// Registry enumeration mask. (`0xC0000000`)
    pub const SYSTEM_SERVICE_REG_ENUM_VALUE_MASK: Self = Self(0xC000_0000);
    /// Flag bit for [`IndexGroup::SYSTEM_SERVICE_START_PROCESS`](super::IndexGroup::SYSTEM_SERVICE_START_PROCESS)
    /// requests. Set this bit to start the process with a hidden window. (`0x00010000`)
    pub const SYSTEM_SERVICE_START_PROCESS_HIDDEN: Self = Self(0x0001_0000);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TIME_SERVICES`](super::IndexGroup::SYSTEM_SERVICE_TIME_SERVICES)
    /// requests reading/writing the local system time. (`5`)
    pub const SYSTEM_SERVICE_TIME_LOCAL: Self = Self(5);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TIME_SERVICES`](super::IndexGroup::SYSTEM_SERVICE_TIME_SERVICES)
    /// requests reading/writing the UTC system time. (`7`)
    pub const SYSTEM_SERVICE_TIME_UTC: Self = Self(7);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TIME_SERVICES`](super::IndexGroup::SYSTEM_SERVICE_TIME_SERVICES)
    /// requests reading the time zone. (`6`)
    pub const SYSTEM_SERVICE_TIME_ZONE_INFO: Self = Self(6);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_SYS_CONTROL`](super::IndexGroup::SYSTEM_SERVICE_SYS_CONTROL)
    /// requests reading the state TwinCAT goes into when the target starts. (`1`)
    pub const SYSTEM_SERVICE_STARTUP_STATE: Self = Self(1);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_SYS_CONTROL`](super::IndexGroup::SYSTEM_SERVICE_SYS_CONTROL)
    /// requests reading the version of the operating system. (`8`)
    pub const SYSTEM_SERVICE_OS_VERSION: Self = Self(8);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the full target info XML blob. (`1`)
    pub const SYSTEM_SERVICE_TARGET_INFO_XML: Self = Self(1);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the target type. (`2`)
    pub const SYSTEM_SERVICE_TARGET_INFO_TYPE: Self = Self(2);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the target platform (fixed 64 bytes). (`4`)
    pub const SYSTEM_SERVICE_TARGET_INFO_PLATFORM: Self = Self(4);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the project GUID (16 bytes). (`5`)
    pub const SYSTEM_SERVICE_TARGET_INFO_PROJECT_GUID: Self = Self(5);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the project version GUID (16 bytes). (`6`)
    pub const SYSTEM_SERVICE_TARGET_INFO_PROJECT_VERSION_GUID: Self = Self(6);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the project name. (`7`)
    pub const SYSTEM_SERVICE_TARGET_INFO_PROJECT_NAME: Self = Self(7);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading the self-signed certificate fingerprint (fixed 129 bytes). (`9`)
    pub const SYSTEM_SERVICE_TARGET_INFO_CERT_FINGERPRINT: Self = Self(9);

    /// Offset for [`IndexGroup::LICENSE_SYSTEM_INFO`](super::IndexGroup::LICENSE_SYSTEM_INFO)
    /// requests reading the 16-byte system ID (a COM-style GUID). (`1`)
    pub const LICENSE_SYSTEM_ID: Self = Self(1);
    /// Offset for [`IndexGroup::LICENSE_SYSTEM_INFO`](super::IndexGroup::LICENSE_SYSTEM_INFO)
    /// requests reading the 16-bit platform ID. (`2`)
    pub const LICENSE_PLATFORM_ID: Self = Self(2);
    /// Offset for [`IndexGroup::LICENSE_SYSTEM_INFO`](super::IndexGroup::LICENSE_SYSTEM_INFO)
    /// requests reading the 32-bit volume number. (`5`)
    pub const LICENSE_VOLUME_NO: Self = Self(5);

    /// Offset for [`IndexGroup::R0_REALTIME_DEVICE_INFO`](super::IndexGroup::R0_REALTIME_DEVICE_INFO)
    /// requests reading the current/maximum/limit CPU latency. (`2`)
    pub const R0_REALTIME_READ_LATENCY: Self = Self(2);
    /// Offset for [`IndexGroup::R0_REALTIME_DEVICE_INFO`](super::IndexGroup::R0_REALTIME_DEVICE_INFO)
    /// requests reading the 32-bit real-time load in percent. Not documented by Beckhoff. (`6`)
    pub const R0_REALTIME_LOAD: Self = Self(6);
    /// Offset for [`IndexGroup::R0_REALTIME_DEVICE_INFO`](super::IndexGroup::R0_REALTIME_DEVICE_INFO)
    /// requests resetting the maximum CPU latency counter, returning its prior value. (`11`)
    pub const R0_REALTIME_RESET_LATENCY: Self = Self(11);
    /// Offset for [`IndexGroup::R0_REALTIME_DEVICE_INFO`](super::IndexGroup::R0_REALTIME_DEVICE_INFO)
    /// requests reading the CPU settings block (core counts, affinity mask, CPU type/family/frequency).
    /// (`13`)
    pub const R0_REALTIME_CPU_SETTINGS: Self = Self(13);

    /// Offset for [`IndexGroup::DEVICE_CONTEXT_DATA`](super::IndexGroup::DEVICE_CONTEXT_DATA)
    /// requests reading the cycle time of each context. (`2`)
    pub const DEVICE_CONTEXT_CYCLE_TIMES: Self = Self(2);

    /// Offset for [`IndexGroup::ROUTER_SYSTEM_INFO`](super::IndexGroup::ROUTER_SYSTEM_INFO)
    /// requests reading the router status. (`1`)
    pub const ROUTER_STATUS: Self = Self(1);
    /// Offset for [`IndexGroup::ROUTER_PORTS`](super::IndexGroup::ROUTER_PORTS)
    /// requests reading all ports. (`1`)
    pub const ROUTER_PORTS_ALL: Self = Self(1);
    /// Offset for [`IndexGroup::ROUTER_REMOTES`](super::IndexGroup::ROUTER_REMOTES)
    /// requests reading all remotes. (`1`)
    pub const ROUTER_REMOTES_ALL: Self = Self(1);
    /// Offset for [`IndexGroup::ROUTER_REMOTES`](super::IndexGroup::ROUTER_REMOTES)
    /// requests reading the number of remotes. (`2`)
    pub const ROUTER_REMOTES_COUNT: Self = Self(2);

    /// Offset for [`IndexGroup::IO_DEVICES`](super::IndexGroup::IO_DEVICES)
    /// requests reading the IDs of all devices. (`1`)
    pub const IO_DEVICE_IDS: Self = Self(1);
    /// Offset for [`IndexGroup::IO_DEVICES`](super::IndexGroup::IO_DEVICES)
    /// requests reading the number of devices. (`2`)
    pub const IO_DEVICE_COUNT: Self = Self(2);
    /// Offset for [`IndexGroup::IO_DEVICES`](super::IndexGroup::IO_DEVICES)
    /// requests with a device ID, reading the name of the device. (`1`)
    pub const IO_DEVICE_NAME: Self = Self(1);
    /// Offset for [`IndexGroup::IO_DEVICES`](super::IndexGroup::IO_DEVICES)
    /// requests with a device ID, reading the Net ID of the device. (`5`)
    pub const IO_DEVICE_NET_ID: Self = Self(5);
    /// Offset for [`IndexGroup::IO_DEVICES`](super::IndexGroup::IO_DEVICES)
    /// requests with a device ID, reading the type of the device. (`7`)
    pub const IO_DEVICE_TYPE: Self = Self(7);

    /// Offset for [`IndexGroup::ETHERCAT_MASTER_STATE`](super::IndexGroup::ETHERCAT_MASTER_STATE)
    /// requests reading the current state. (`0x0100`)
    pub const ETHERCAT_MASTER_CURRENT_STATE: Self = Self(0x0100);

    /// Offset for [`IndexGroup::AMS_LOGGER`](super::IndexGroup::AMS_LOGGER)
    /// requests reading whether the logger is capturing, or starting and stopping it. (`1`)
    pub const AMS_LOGGER_MODE: Self = Self(1);
    /// Offset for [`IndexGroup::AMS_LOGGER`](super::IndexGroup::AMS_LOGGER)
    /// requests reading the maximum size of a capture file in bytes. (`3`)
    pub const AMS_LOGGER_FILE_SIZE: Self = Self(3);
    /// Offset for [`IndexGroup::AMS_LOGGER`](super::IndexGroup::AMS_LOGGER)
    /// requests reading the size of the capture buffer in bytes. (`4`)
    pub const AMS_LOGGER_BUFFER_SIZE: Self = Self(4);
    /// Offset for [`IndexGroup::AMS_LOGGER`](super::IndexGroup::AMS_LOGGER)
    /// requests reading the name of the current capture file. (`12`)
    pub const AMS_LOGGER_CAPTURE_FILE: Self = Self(12);
    /// Offset for [`IndexGroup::AMS_LOGGER`](super::IndexGroup::AMS_LOGGER)
    /// requests reading the name captures are saved under. (`13`)
    pub const AMS_LOGGER_AUTO_SAVE_FILE: Self = Self(13);
    /// Offset for [`IndexGroup::AMS_LOGGER`](super::IndexGroup::AMS_LOGGER)
    /// requests reading whether captures are saved. (`14`)
    pub const AMS_LOGGER_AUTO_SAVE: Self = Self(14);

    /// Offset for [`IndexGroup::EVENT_LOGGER_EVENTS`](super::IndexGroup::EVENT_LOGGER_EVENTS)
    /// requests reading the active alarms. (`1`)
    pub const EVENT_LOGGER_ACTIVE_ALARMS: Self = Self(1);
    /// Offset for [`IndexGroup::EVENT_LOGGER_EVENTS`](super::IndexGroup::EVENT_LOGGER_EVENTS)
    /// requests reading the logged events. (`2`)
    pub const EVENT_LOGGER_LOGGED_EVENTS: Self = Self(2);

    /// Flag bit for [`IndexGroup::COE_SDO`](super::IndexGroup::COE_SDO) requests. Set this bit to
    /// read or write all entries of an object at once. (`0x0100`)
    pub const COE_COMPLETE_ACCESS: Self = Self(0x0100);

    /// Offset for [`IndexGroup::SYSTEM_SERVICE_IP_HELPER`](super::IndexGroup::SYSTEM_SERVICE_IP_HELPER)
    /// requests reading the network adapters. (`1`)
    pub const SYSTEM_SERVICE_IP_HELPER_ADAPTERS: Self = Self(1);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_IP_HELPER`](super::IndexGroup::SYSTEM_SERVICE_IP_HELPER)
    /// requests looking up the IPv4 address of a host name. (`4`)
    pub const SYSTEM_SERVICE_IP_HELPER_RESOLVE_HOST_NAME: Self = Self(4);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_IP_HELPER`](super::IndexGroup::SYSTEM_SERVICE_IP_HELPER)
    /// requests reading the IPv4 addresses. (`6`)
    pub const SYSTEM_SERVICE_IP_HELPER_ADDRESSES: Self = Self(6);

    /// Flag bit for System Service requests that find, hash, or read the status of files, and that
    /// create or remove directories. Set this bit if the path is UTF-8. Without it the path, and
    /// names in the answer, are in the target's ANSI code page. Requests that open, delete, rename,
    /// or copy files use [`AdsFileFlags::UTF8`](super::AdsFileFlags::UTF8) instead. (`0x00010000`)
    pub const SYSTEM_SERVICE_FILE_UTF8: Self = Self(0x0001_0000);

    /// Offset for [`IndexGroup::SYSTEM_SERVICE_TARGET_INFO`](super::IndexGroup::SYSTEM_SERVICE_TARGET_INFO)
    /// requests reading whether the target is a user-mode runtime. (`10`)
    pub const SYSTEM_SERVICE_TARGET_INFO_IS_USER_MODE: Self = Self(10);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_IP_HOSTNAME`](super::IndexGroup::SYSTEM_SERVICE_IP_HOSTNAME)
    /// requests reading the fully qualified host name. (`1`)
    pub const SYSTEM_SERVICE_IP_HOSTNAME_FQDN: Self = Self(1);

    /// Offset for [`IndexGroup::SYSTEM_SERVICE_ENV_VARS`](super::IndexGroup::SYSTEM_SERVICE_ENV_VARS)
    /// requests reading the variables TwinCAT adds. (`1`)
    pub const SYSTEM_SERVICE_ENV_VARS_TWINCAT: Self = Self(1);
    /// Offset for [`IndexGroup::SYSTEM_SERVICE_ENV_VARS`](super::IndexGroup::SYSTEM_SERVICE_ENV_VARS)
    /// requests replacing the variables in a UTF-8 string. (`4`)
    pub const SYSTEM_SERVICE_ENV_VARS_EXPAND: Self = Self(4);

    /// Create a new index offset instance.
    pub const fn new(index_offset: u32) -> Self {
        Self(index_offset)
    }

    /// Returns the index offset as an u32.
    pub const fn as_u32(&self) -> u32 {
        self.0
    }

    /// Convert the index offset to a byte array.
    pub const fn to_bytes(&self) -> [u8; IndexOffset::LENGTH] {
        self.0.to_le_bytes()
    }

    /// Convert a byte array to an index offset.
    pub const fn from_bytes(bytes: [u8; IndexOffset::LENGTH]) -> Self {
        Self(u32::from_le_bytes(bytes))
    }
}

impl From<u32> for IndexOffset {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

impl From<IndexOffset> for u32 {
    fn from(value: IndexOffset) -> Self {
        value.0
    }
}

impl From<[u8; IndexOffset::LENGTH]> for IndexOffset {
    fn from(bytes: [u8; IndexOffset::LENGTH]) -> Self {
        Self::from_bytes(bytes)
    }
}

impl From<&[u8; IndexOffset::LENGTH]> for IndexOffset {
    fn from(bytes: &[u8; IndexOffset::LENGTH]) -> Self {
        Self::from_bytes(*bytes)
    }
}

impl From<IndexOffset> for [u8; IndexOffset::LENGTH] {
    fn from(value: IndexOffset) -> Self {
        value.to_bytes()
    }
}

impl Default for IndexOffset {
    fn default() -> Self {
        Self::ZERO
    }
}

impl std::fmt::Display for IndexOffset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl<T: Into<u32>> std::ops::Add<T> for IndexOffset {
    type Output = Self;
    fn add(self, rhs: T) -> Self::Output {
        Self(self.0 + rhs.into())
    }
}

impl<T: Into<u32>> std::ops::AddAssign<T> for IndexOffset {
    fn add_assign(&mut self, rhs: T) {
        self.0 += rhs.into();
    }
}

impl<T: Into<u32>> std::ops::Sub<T> for IndexOffset {
    type Output = Self;
    fn sub(self, rhs: T) -> Self::Output {
        Self(self.0 - rhs.into())
    }
}

impl<T: Into<u32>> std::ops::SubAssign<T> for IndexOffset {
    fn sub_assign(&mut self, rhs: T) {
        self.0 -= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::Mul<T> for IndexOffset {
    type Output = Self;
    fn mul(self, rhs: T) -> Self::Output {
        Self(self.0 * rhs.into())
    }
}

impl<T: Into<u32>> std::ops::MulAssign<T> for IndexOffset {
    fn mul_assign(&mut self, rhs: T) {
        self.0 *= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::Div<T> for IndexOffset {
    type Output = Self;
    fn div(self, rhs: T) -> Self::Output {
        Self(self.0 / rhs.into())
    }
}

impl<T: Into<u32>> std::ops::DivAssign<T> for IndexOffset {
    fn div_assign(&mut self, rhs: T) {
        self.0 /= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::Rem<T> for IndexOffset {
    type Output = Self;
    fn rem(self, rhs: T) -> Self::Output {
        Self(self.0 % rhs.into())
    }
}

impl<T: Into<u32>> std::ops::RemAssign<T> for IndexOffset {
    fn rem_assign(&mut self, rhs: T) {
        self.0 %= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::BitAnd<T> for IndexOffset {
    type Output = Self;
    fn bitand(self, rhs: T) -> Self::Output {
        Self(self.0 & rhs.into())
    }
}

impl<T: Into<u32>> std::ops::BitAndAssign<T> for IndexOffset {
    fn bitand_assign(&mut self, rhs: T) {
        self.0 &= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::BitOr<T> for IndexOffset {
    type Output = Self;
    fn bitor(self, rhs: T) -> Self::Output {
        Self(self.0 | rhs.into())
    }
}

impl<T: Into<u32>> std::ops::BitOrAssign<T> for IndexOffset {
    fn bitor_assign(&mut self, rhs: T) {
        self.0 |= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::BitXor<T> for IndexOffset {
    type Output = Self;
    fn bitxor(self, rhs: T) -> Self::Output {
        Self(self.0 ^ rhs.into())
    }
}

impl<T: Into<u32>> std::ops::BitXorAssign<T> for IndexOffset {
    fn bitxor_assign(&mut self, rhs: T) {
        self.0 ^= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::Shl<T> for IndexOffset {
    type Output = Self;
    fn shl(self, rhs: T) -> Self::Output {
        Self(self.0 << rhs.into())
    }
}

impl<T: Into<u32>> std::ops::ShlAssign<T> for IndexOffset {
    fn shl_assign(&mut self, rhs: T) {
        self.0 <<= rhs.into();
    }
}

impl<T: Into<u32>> std::ops::Shr<T> for IndexOffset {
    type Output = Self;
    fn shr(self, rhs: T) -> Self::Output {
        Self(self.0 >> rhs.into())
    }
}

impl<T: Into<u32>> std::ops::ShrAssign<T> for IndexOffset {
    fn shr_assign(&mut self, rhs: T) {
        self.0 >>= rhs.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let io = IndexOffset::new(0x0001_F400);
        assert_eq!(io.as_u32(), 0x0001_F400);
        assert_eq!(IndexOffset::from_bytes(io.to_bytes()), io);
    }

    #[test]
    fn default_is_zero() {
        assert_eq!(IndexOffset::default(), IndexOffset::ZERO);
    }
}
