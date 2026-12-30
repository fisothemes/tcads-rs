use super::error::AdsOsVersionError;
use super::string::c_string;
use std::fmt;

/// The version of the target's operating system, returned by a
/// [`SYSTEM_SERVICE_OS_VERSION`](super::IndexOffset::SYSTEM_SERVICE_OS_VERSION) read.
///
/// Displays as `major.minor.build`, e.g. `10.0.19045`. Windows 11 also reports `10.0`, with a build
/// of `22000` or higher.
///
/// # Wire Format
///
/// A Windows `OSVERSIONINFOW`. User mode runtimes, TwinCAT/BSD and Beckhoff RT Linux send the shorter
/// `OSVERSIONINFOA` instead, where `service_pack` has one byte per character.
///
/// | Offset | Size | Field                                        |
/// |--------|------|----------------------------------------------|
/// | 0      | 4    | Length of the structure, `276` or `148`      |
/// | 4      | 4    | `major`                                      |
/// | 8      | 4    | `minor`                                      |
/// | 12     | 4    | `build`                                      |
/// | 16     | 4    | `platform_id`                                |
/// | 20     | 256  | `service_pack`, null-terminated UTF-16, or 128 bytes of text |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsOsVersion {
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    service_pack: String,
}

impl AdsOsVersion {
    /// Wire length of [`AdsOsVersion`] in bytes, with the service pack in UTF-16.
    pub const LENGTH: usize = 276;

    /// Wire length of the shorter form, with one byte for each character of the service pack.
    pub const SHORT_LENGTH: usize = 148;

    /// Returns the major version.
    pub fn major(&self) -> u32 {
        self.major
    }

    /// Returns the minor version.
    pub fn minor(&self) -> u32 {
        self.minor
    }

    /// Returns the build number.
    pub fn build(&self) -> u32 {
        self.build
    }

    /// Returns the Windows platform ID, `2` for Windows NT and everything based on it.
    pub fn platform_id(&self) -> u32 {
        self.platform_id
    }

    /// Returns the name of the installed service pack, empty if there is none.
    ///
    /// Beckhoff RT Linux and TwinCAT/BSD have the name of the operating system here, `Linux` or
    /// `TwinCAT/BSD`.
    pub fn service_pack(&self) -> &str {
        &self.service_pack
    }

    /// Tries to parse [`AdsOsVersion`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsOsVersionError> {
        let service_pack = match data.len() {
            Self::LENGTH => {
                let units: Vec<u16> = data[20..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|unit| u16::from_le_bytes(*unit))
                    .take_while(|&unit| unit != 0)
                    .collect();
                String::from_utf16_lossy(&units)
            }
            Self::SHORT_LENGTH => c_string(&data[20..]),
            got => {
                return Err(AdsOsVersionError::UnexpectedLength {
                    expected: Self::LENGTH,
                    got,
                });
            }
        };

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);

        Ok(Self {
            major: u32_at(4),
            minor: u32_at(8),
            build: u32_at(12),
            platform_id: u32_at(16),
            service_pack,
        })
    }
}

impl TryFrom<&[u8]> for AdsOsVersion {
    type Error = AdsOsVersionError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

impl fmt::Display for AdsOsVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_fields() {
        let mut data: Vec<u8> = [276u32, 6, 1, 7601, 2]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        data.extend("Service Pack 1".encode_utf16().flat_map(u16::to_le_bytes));
        data.resize(AdsOsVersion::LENGTH, 0);

        let version = AdsOsVersion::try_from_slice(&data).unwrap();

        assert_eq!(
            (version.major(), version.minor(), version.build()),
            (6, 1, 7601)
        );
        assert_eq!(version.platform_id(), 2);
        assert_eq!(version.service_pack(), "Service Pack 1");
        assert_eq!(version.to_string(), "6.1.7601");
    }

    /// The answer of Beckhoff RT Linux.
    #[test]
    fn decodes_the_short_form() {
        let mut data: Vec<u8> = [148u32, 6, 12, 0, 0]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        data.extend(b"Linux");
        data.resize(AdsOsVersion::SHORT_LENGTH, 0);

        let version = AdsOsVersion::try_from_slice(&data).unwrap();

        assert_eq!(version.to_string(), "6.12.0");
        assert_eq!(version.service_pack(), "Linux");
    }

    #[test]
    fn rejects_wrong_length() {
        assert_eq!(
            AdsOsVersion::try_from_slice(&[0; 150]),
            Err(AdsOsVersionError::UnexpectedLength {
                expected: 276,
                got: 150
            })
        );
    }
}
