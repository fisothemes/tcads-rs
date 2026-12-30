use super::error::AdsFileEntryError;
use super::file_attributes::AdsFileAttributes;
use super::file_handle::AdsFileHandle;
use super::filetime::WindowsFileTime;
use super::string::c_string;

/// A file or directory found by a
/// [`SYSTEM_SERVICE_FFILEFIND`](super::IndexGroup::SYSTEM_SERVICE_FFILEFIND) request.
///
/// # Wire Format
///
/// The search handle, followed by a Windows `WIN32_FIND_DATAA`.
///
/// | Offset | Size | Field                              |
/// |--------|------|------------------------------------|
/// | 0      | 4    | `handle`                           |
/// | 4      | 4    | `attributes`                       |
/// | 8      | 8    | `creation_time`                    |
/// | 16     | 8    | `access_time`                      |
/// | 24     | 8    | `modified_time`                    |
/// | 32     | 4    | `size` (upper half)                |
/// | 36     | 4    | `size` (lower half)                |
/// | 40     | 8    | reserved                           |
/// | 48     | 260  | `name`                             |
/// | 308    | 14   | short (8.3) name, not decoded      |
/// | 322    | 2    | padding, only sent by Windows      |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsFileEntry {
    handle: AdsFileHandle,
    attributes: AdsFileAttributes,
    creation_time: WindowsFileTime,
    access_time: WindowsFileTime,
    modified_time: WindowsFileTime,
    size: u64,
    name: String,
}

impl AdsFileEntry {
    /// Wire length of an [`AdsFileEntry`] in bytes, with the padding at its end.
    pub const LENGTH: usize = 324;

    /// Wire length without the padding, as sent by TwinCAT/BSD and Beckhoff RT Linux.
    pub const MIN_LENGTH: usize = 322;

    /// Returns the handle of the search, used to ask for the next entry and to close the search.
    pub fn handle(&self) -> AdsFileHandle {
        self.handle
    }

    /// Returns the file's attributes.
    pub fn attributes(&self) -> AdsFileAttributes {
        self.attributes
    }

    /// Returns the file's creation time.
    pub fn creation_time(&self) -> WindowsFileTime {
        self.creation_time
    }

    /// Returns the file's last access time.
    pub fn access_time(&self) -> WindowsFileTime {
        self.access_time
    }

    /// Returns the file's last modified time.
    pub fn modified_time(&self) -> WindowsFileTime {
        self.modified_time
    }

    /// Returns the file's size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Returns the file's name without its directory.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns `true` if this entry is a directory.
    pub fn is_directory(&self) -> bool {
        self.attributes.is_directory()
    }

    /// Tries to parse an [`AdsFileEntry`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsFileEntryError> {
        if data.len() != Self::LENGTH && data.len() != Self::MIN_LENGTH {
            return Err(AdsFileEntryError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let u64_at =
            |low: usize, high: usize| u64::from(u32_at(low)) | u64::from(u32_at(high)) << 32;

        Ok(Self {
            handle: AdsFileHandle::from(u32_at(0)),
            attributes: AdsFileAttributes::from_bytes([data[4], data[5], data[6], data[7]]),
            creation_time: WindowsFileTime::from_raw(u64_at(8, 12)),
            access_time: WindowsFileTime::from_raw(u64_at(16, 20)),
            modified_time: WindowsFileTime::from_raw(u64_at(24, 28)),
            size: u64_at(36, 32),
            name: c_string(&data[48..308]),
        })
    }
}

impl TryFrom<&[u8]> for AdsFileEntry {
    type Error = AdsFileEntryError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_fields() {
        let mut data = vec![0u8; AdsFileEntry::LENGTH];
        data[0..4].copy_from_slice(&0xF750u32.to_le_bytes());
        data[4..8].copy_from_slice(&0x0010u32.to_le_bytes()); // DIRECTORY
        data[8..16].copy_from_slice(&1_000u64.to_le_bytes());
        data[16..24].copy_from_slice(&2_000u64.to_le_bytes());
        data[24..32].copy_from_slice(&3_000u64.to_le_bytes());
        data[32..36].copy_from_slice(&1u32.to_le_bytes());
        data[36..40].copy_from_slice(&2u32.to_le_bytes());
        data[48..57].copy_from_slice(b"data.txt\0");

        let entry = AdsFileEntry::try_from_slice(&data).unwrap();

        assert_eq!(entry.handle().as_u32(), 0xF750);
        assert!(entry.is_directory());
        assert_eq!(entry.creation_time().as_raw(), 1_000);
        assert_eq!(entry.access_time().as_raw(), 2_000);
        assert_eq!(entry.modified_time().as_raw(), 3_000);
        assert_eq!(entry.size(), 0x1_0000_0002);
        assert_eq!(entry.name(), "data.txt");
    }

    #[test]
    fn padding_is_optional() {
        let mut data = vec![0u8; AdsFileEntry::MIN_LENGTH];
        data[48..57].copy_from_slice(b"data.txt\0");

        let entry = AdsFileEntry::try_from_slice(&data).unwrap();
        assert_eq!(entry.name(), "data.txt");
    }

    #[test]
    fn rejects_wrong_length() {
        for length in [0, 320, 321, 323, 325] {
            assert!(AdsFileEntry::try_from_slice(&vec![0; length]).is_err());
        }
    }
}
