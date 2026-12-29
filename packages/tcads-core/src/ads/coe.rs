use super::error::AdsCoeError;
use super::string::c_string;
use bitflags::bitflags;
use std::fmt;

/// The description of an object in the CoE object dictionary of an EtherCAT device, returned by a
/// [`COE_SDO_INFO_OBJECT`](super::IndexGroup::COE_SDO_INFO_OBJECT) read.
///
/// # Wire Format
///
/// | Offset | Size | Field           | Description                                       |
/// |--------|------|-----------------|---------------------------------------------------|
/// | 0      | 2    | `index`         | Index of the object                               |
/// | 2      | 2    | `data_type`     | CANopen data type, or the index of a structure    |
/// | 4      | 1    | `max_subindex`  | Highest subindex                                  |
/// | 5      | 1    | `kind`          | [`AdsCoeObjectKind`]                              |
/// | 6      | dyn  | `name`          | Everything that is left, null-terminated          |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsCoeObjectInfo {
    index: u16,
    data_type: u16,
    max_subindex: u8,
    kind: AdsCoeObjectKind,
    name: String,
}

impl AdsCoeObjectInfo {
    /// Length of the part before the name in bytes.
    pub const MIN_LENGTH: usize = 6;

    /// Returns the index of the object.
    pub fn index(&self) -> u16 {
        self.index
    }

    /// Returns the CANopen data type, e.g. `7` for an unsigned 32-bit number.
    pub fn data_type(&self) -> u16 {
        self.data_type
    }

    /// Returns the highest subindex the object can have, `0` if it is a single value.
    pub fn max_subindex(&self) -> u8 {
        self.max_subindex
    }

    /// Returns whether the object is a single value, an array, or a record.
    pub fn kind(&self) -> AdsCoeObjectKind {
        self.kind
    }

    /// Returns the name of the object.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Tries to parse an [`AdsCoeObjectInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsCoeError> {
        let Some((head, name)) = data.split_first_chunk::<{ Self::MIN_LENGTH }>() else {
            return Err(AdsCoeError::TooShort {
                expected: Self::MIN_LENGTH,
                got: data.len(),
            });
        };

        Ok(Self {
            index: u16::from_le_bytes([head[0], head[1]]),
            data_type: u16::from_le_bytes([head[2], head[3]]),
            max_subindex: head[4],
            kind: head[5].into(),
            name: c_string(name),
        })
    }
}

impl TryFrom<&[u8]> for AdsCoeObjectInfo {
    type Error = AdsCoeError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// What an object in a CoE object dictionary is made of.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsCoeObjectKind {
    /// A single value.
    Variable,
    /// Several values of the same type.
    Array,
    /// Several values of different types.
    Record,
    /// A kind not defined in the library.
    Unknown(u8),
}

impl From<u8> for AdsCoeObjectKind {
    fn from(value: u8) -> Self {
        match value {
            7 => Self::Variable,
            8 => Self::Array,
            9 => Self::Record,
            value => Self::Unknown(value),
        }
    }
}

impl From<AdsCoeObjectKind> for u8 {
    fn from(value: AdsCoeObjectKind) -> Self {
        match value {
            AdsCoeObjectKind::Variable => 7,
            AdsCoeObjectKind::Array => 8,
            AdsCoeObjectKind::Record => 9,
            AdsCoeObjectKind::Unknown(value) => value,
        }
    }
}

/// The description of one entry of an object in a CoE object dictionary, returned by a
/// [`COE_SDO_INFO_ENTRY`](super::IndexGroup::COE_SDO_INFO_ENTRY) read.
///
/// # Wire Format
///
/// | Offset | Size | Field        | Description                                              |
/// |--------|------|--------------|----------------------------------------------------------|
/// | 0      | 2    | `index`      | Index of the object                                      |
/// | 2      | 1    | `subindex`   | Subindex of the entry                                    |
/// | 3      | 1    | `value_info` | Which optional values come before the name               |
/// | 4      | 2    | `data_type`  | CANopen data type                                        |
/// | 6      | 2    | `bit_length` | Length of the value in bits                              |
/// | 8      | 2    | `access`     | [`AdsCoeAccess`]                                         |
/// | 10     | dyn  | `name`       | Everything that is left, null-terminated                 |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsCoeEntryInfo {
    index: u16,
    subindex: u8,
    data_type: u16,
    bit_length: u16,
    access: AdsCoeAccess,
    name: Option<String>,
}

impl AdsCoeEntryInfo {
    /// Length of the part before the name in bytes.
    pub const MIN_LENGTH: usize = 10;

    /// Returns the index of the object.
    pub fn index(&self) -> u16 {
        self.index
    }

    /// Returns the subindex of the entry.
    pub fn subindex(&self) -> u8 {
        self.subindex
    }

    /// Returns the CANopen data type, e.g. `7` for an unsigned 32-bit number.
    pub fn data_type(&self) -> u16 {
        self.data_type
    }

    /// Returns the length of the value in bits.
    pub fn bit_length(&self) -> u16 {
        self.bit_length
    }

    /// Returns when the entry can be read and written.
    pub fn access(&self) -> AdsCoeAccess {
        self.access
    }

    /// Returns the name of the entry. It can be empty for the only entry of an
    /// [`AdsCoeObjectKind::Variable`].
    ///
    /// It is `None` if the device sent optional values such as a unit or limits before it. The library
    /// does not decode them, so it does not know where the name starts.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Tries to parse an [`AdsCoeEntryInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsCoeError> {
        let Some((head, name)) = data.split_first_chunk::<{ Self::MIN_LENGTH }>() else {
            return Err(AdsCoeError::TooShort {
                expected: Self::MIN_LENGTH,
                got: data.len(),
            });
        };
        let u16_at = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);

        Ok(Self {
            index: u16_at(0),
            subindex: head[2],
            data_type: u16_at(4),
            bit_length: u16_at(6),
            access: AdsCoeAccess::from_bits_retain(u16_at(8)),
            name: (head[3] == 0).then(|| c_string(name)),
        })
    }
}

impl TryFrom<&[u8]> for AdsCoeEntryInfo {
    type Error = AdsCoeError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

bitflags! {
    /// When an entry of a CoE object dictionary can be read and written, and what it is used for. See
    /// [`AdsCoeEntryInfo`].
    #[derive(
        serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default,
    )]
    #[repr(transparent)]
    pub struct AdsCoeAccess: u16 {
        /// The entry can be read in PREOP.
        const READ_PREOP = 1 << 0;
        /// The entry can be read in SAFEOP.
        const READ_SAFEOP = 1 << 1;
        /// The entry can be read in OP.
        const READ_OP = 1 << 2;
        /// The entry can be written in PREOP.
        const WRITE_PREOP = 1 << 3;
        /// The entry can be written in SAFEOP.
        const WRITE_SAFEOP = 1 << 4;
        /// The entry can be written in OP.
        const WRITE_OP = 1 << 5;
        /// The entry can be part of the process data the device receives.
        const RX_PDO = 1 << 6;
        /// The entry can be part of the process data the device sends.
        const TX_PDO = 1 << 7;
        /// The device can store the entry.
        const BACKUP = 1 << 8;
        /// The entry is a setting for the start of the device.
        const SETTING = 1 << 9;
    }
}

impl fmt::Display for AdsCoeAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("None")
        } else {
            bitflags::parser::to_writer(self, f)
        }
    }
}

impl fmt::Debug for AdsCoeAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple(stringify!(AdsCoeAccess))
            .field(&format_args!("{:#06X}", self.bits()))
            .field(&format_args!("{}", self))
            .finish()
    }
}

/// Which objects of a CoE object dictionary to list.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsCoeObjectList {
    /// All objects.
    All,
    /// Objects that can be part of the process data the device receives.
    RxPdo,
    /// Objects that can be part of the process data the device sends.
    TxPdo,
    /// Objects the device can store.
    Backup,
    /// Settings for the start of the device.
    Settings,
}

impl From<AdsCoeObjectList> for u16 {
    fn from(value: AdsCoeObjectList) -> Self {
        match value {
            AdsCoeObjectList::All => 1,
            AdsCoeObjectList::RxPdo => 2,
            AdsCoeObjectList::TxPdo => 3,
            AdsCoeObjectList::Backup => 4,
            AdsCoeObjectList::Settings => 5,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read from the EAP device of TwinCAT 3.1.4026.
    #[test]
    fn decodes_object_info() {
        let info =
            AdsCoeObjectInfo::try_from_slice(b"\x18\x10\x05\x00\x04\x09Identity Info\0").unwrap();

        assert_eq!(info.index(), 0x1018);
        assert_eq!(info.data_type(), 5);
        assert_eq!(info.max_subindex(), 4);
        assert_eq!(info.kind(), AdsCoeObjectKind::Record);
        assert_eq!(info.name(), "Identity Info");
    }

    /// Read from the EAP device of TwinCAT 3.1.4026.
    #[test]
    fn decodes_entry_info() {
        let info =
            AdsCoeEntryInfo::try_from_slice(b"\x18\x10\x01\x00\x07\x00\x20\x00\x07\x00Vendor ID\0")
                .unwrap();

        assert_eq!((info.index(), info.subindex()), (0x1018, 1));
        assert_eq!((info.data_type(), info.bit_length()), (7, 32));
        assert_eq!(
            info.access(),
            AdsCoeAccess::READ_PREOP | AdsCoeAccess::READ_SAFEOP | AdsCoeAccess::READ_OP
        );
        assert_eq!(info.name(), Some("Vendor ID"));
    }

    #[test]
    fn leaves_out_a_name_after_optional_values() {
        let info =
            AdsCoeEntryInfo::try_from_slice(b"\x18\x10\x01\x08\x07\x00\x20\x00\x07\x00\x01\x02A\0")
                .unwrap();
        assert_eq!(info.name(), None);
    }

    #[test]
    fn rejects_short_data() {
        assert_eq!(
            AdsCoeObjectInfo::try_from_slice(&[0; 5]),
            Err(AdsCoeError::TooShort {
                expected: 6,
                got: 5
            })
        );
        assert!(AdsCoeEntryInfo::try_from_slice(&[0; 9]).is_err());
        assert_eq!(
            AdsCoeObjectInfo::try_from_slice(&[0; 6]).unwrap().name(),
            ""
        );
    }
}
