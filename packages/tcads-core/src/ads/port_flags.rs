use bitflags::bitflags;
use std::fmt;

bitflags! {
    /// Attributes of a port registered on the AMS router. See [`AdsPortInfo`](super::AdsPortInfo).
    #[derive(
        serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default,
    )]
    #[repr(transparent)]
    pub struct AdsPortFlags: u32 {
        /// The port speaks ADS.
        const ADS = 1 << 0;
        /// The port answers requests.
        const SERVER = 1 << 1;
        /// The port sends requests.
        const CLIENT = 1 << 2;
        /// The port has a symbol table.
        const HAS_SYMBOLS = 1 << 3;
        /// The port is used for synchronous calls.
        const SYNC = 1 << 4;
        /// The port receives asynchronously.
        const ASYNC_RECEIVE = 1 << 5;
        /// The port is called when idle.
        const IDLE_CALL = 1 << 6;
        /// The port uses Secure ADS.
        const ADS_SECURE = 1 << 7;
        /// The ADS state of the port can't be changed.
        const NO_ADS_CHANGE = 1 << 8;
        /// The port belongs to a Win32 process.
        const WIN32 = 1 << 9;
        /// The port belongs to a user-mode runtime.
        const USER_MODE = 1 << 10;
        /// The port is a Ring 3 file object.
        const R3_FILE_OBJECT = 1 << 31;
    }
}

impl AdsPortFlags {
    /// Wire size in bytes.
    pub const LENGTH: usize = 4;

    /// Creates a new [`AdsPortFlags`] from a raw `u32`, retaining any unknown bits.
    pub const fn new(raw: u32) -> Self {
        Self::from_bits_retain(raw)
    }

    /// Creates from a 4-byte little-endian array.
    pub const fn from_bytes(bytes: [u8; Self::LENGTH]) -> Self {
        Self::from_bits_retain(u32::from_le_bytes(bytes))
    }

    /// Converts to a 4-byte little-endian array.
    pub const fn to_bytes(self) -> [u8; Self::LENGTH] {
        self.bits().to_le_bytes()
    }

    /// Returns the raw `u32` value.
    pub const fn as_raw(self) -> u32 {
        self.bits()
    }
}

impl From<u32> for AdsPortFlags {
    fn from(raw: u32) -> Self {
        Self::from_bits_retain(raw)
    }
}

impl From<AdsPortFlags> for u32 {
    fn from(flags: AdsPortFlags) -> Self {
        flags.bits()
    }
}

impl fmt::Display for AdsPortFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("None")
        } else {
            bitflags::parser::to_writer(self, f)
        }
    }
}

impl fmt::Debug for AdsPortFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple(stringify!(AdsPortFlags))
            .field(&format_args!("{:#010X}", self.bits()))
            .field(&format_args!("{}", self))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_bytes() {
        let flags = AdsPortFlags::ADS | AdsPortFlags::R3_FILE_OBJECT;
        assert_eq!(flags.as_raw(), 0x8000_0001);
        assert_eq!(AdsPortFlags::from_bytes(flags.to_bytes()), flags);
    }

    #[test]
    fn retains_unknown_bits() {
        assert_eq!(AdsPortFlags::new(0x0100_0000).as_raw(), 0x0100_0000);
    }

    #[test]
    fn zero_displays_none() {
        assert_eq!(AdsPortFlags::default().to_string(), "None");
    }
}
