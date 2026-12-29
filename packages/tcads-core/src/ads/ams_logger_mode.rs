/// Whether the AMS logger is capturing, as read from and written to
/// [`AMS_LOGGER_MODE`](super::IndexOffset::AMS_LOGGER_MODE).
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum AmsLoggerMode {
    /// The logger is capturing. (`1`)
    Run,
    /// The logger is stopped. (`2`)
    Stop,
    /// A mode not defined in the library.
    Unknown(u32),
}

impl AmsLoggerMode {
    /// Wire size in bytes.
    pub const LENGTH: usize = 4;

    /// Converts the mode to a 4-byte little-endian array.
    pub fn to_bytes(self) -> [u8; Self::LENGTH] {
        u32::from(self).to_le_bytes()
    }
}

impl From<u32> for AmsLoggerMode {
    fn from(value: u32) -> Self {
        match value {
            1 => Self::Run,
            2 => Self::Stop,
            n => Self::Unknown(n),
        }
    }
}

impl From<AmsLoggerMode> for u32 {
    fn from(value: AmsLoggerMode) -> Self {
        match value {
            AmsLoggerMode::Run => 1,
            AmsLoggerMode::Stop => 2,
            AmsLoggerMode::Unknown(n) => n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips() {
        for (raw, mode) in [
            (1u32, AmsLoggerMode::Run),
            (2, AmsLoggerMode::Stop),
            (9, AmsLoggerMode::Unknown(9)),
        ] {
            assert_eq!(AmsLoggerMode::from(raw), mode);
            assert_eq!(mode.to_bytes(), raw.to_le_bytes());
        }
    }
}
