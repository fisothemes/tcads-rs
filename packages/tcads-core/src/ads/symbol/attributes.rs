use super::error::AdsTypeInfoError;

/// A key-value attribute attached to a type or symbol entry.
///
/// Corresponds to `{attribute 'key' := 'value'}` pragmas in TwinCAT structured text.
///
/// # Wire Format
///
/// | Offset | Size | Field                                  |
/// |--------|------|----------------------------------------|
/// | 0      | 1    | `name_len` (u8, excl. null)            |
/// | 1      | 1    | `value_len` (u8, excl. null)           |
/// | 2      | n+1  | `name` (null-terminated Windows-1252)  |
/// | 3+n    | m+1  | `value` (null-terminated Windows-1252) |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdsAttribute {
    name: String,
    value: String,
}

impl AdsAttribute {
    /// Minimum wire size: 2 length bytes + 2 null terminators.
    pub const MIN_LENGTH: usize = 4;

    /// Creates a new instance of [`AdsAttribute`].
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }

    /// Returns the attribute key/name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the attribute value.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Returns the wire size of this attribute in bytes.
    pub fn wire_size(&self) -> usize {
        let (name, _, _) = encoding_rs::WINDOWS_1252.encode(&self.name);
        let (value, _, _) = encoding_rs::WINDOWS_1252.encode(&self.value);

        2 + name.len() + 1 + value.len() + 1
    }

    /// Parses from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsTypeInfoError> {
        if data.len() < Self::MIN_LENGTH {
            return Err(AdsTypeInfoError::TooShort {
                expected: Self::MIN_LENGTH,
                got: data.len(),
            });
        }
        let name_len = data[0] as usize;
        let value_len = data[1] as usize;
        let name_end = 2 + name_len + 1;
        let value_end = name_end + value_len + 1;

        if data.len() < value_end {
            return Err(AdsTypeInfoError::UnexpectedLength {
                expected: value_end,
                got: data.len(),
            });
        }

        // TwinCAT strings are Windows-1252, not strictly UTF-8.
        // This prevents panics on characters like '°C' or umlauts.
        let (name, _, _) = encoding_rs::WINDOWS_1252.decode(&data[2..name_end.saturating_sub(1)]);
        let (value, _, _) =
            encoding_rs::WINDOWS_1252.decode(&data[name_end..value_end.saturating_sub(1)]);

        Ok(Self {
            name: name.into_owned(),
            value: value.into_owned(),
        })
    }

    /// Serializes this attribute to a byte vector.
    pub fn to_vec(&self) -> Vec<u8> {
        let (name, _, _) = encoding_rs::WINDOWS_1252.encode(&self.name);
        let (value, _, _) = encoding_rs::WINDOWS_1252.encode(&self.value);

        let mut buf = Vec::with_capacity(2 + name.len() + 1 + value.len() + 1);

        // Truncate lengths to 255 to fit in u8 per the protocol spec
        buf.push(name.len().min(255) as u8);
        buf.push(value.len().min(255) as u8);

        buf.extend_from_slice(&name);
        buf.push(0); // Null terminator

        buf.extend_from_slice(&value);
        buf.push(0); // Null terminator

        buf
    }
}

impl TryFrom<&[u8]> for AdsAttribute {
    type Error = AdsTypeInfoError;
    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

impl From<AdsAttribute> for Vec<u8> {
    fn from(attr: AdsAttribute) -> Self {
        attr.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        AdsEnumInfo, AdsFieldInfo, AdsMethodFlags, AdsMethodInfo, AdsMethodParamFlags,
        AdsMethodParamInfo, AdsSymbolFlags, AdsSymbolInfo, AdsTypeFlags, AdsTypeInfo,
    };
    use super::*;

    #[test]
    fn parses_attribute() {
        // attribute 'unit' := 'mm'
        // name_len: 4, value_len: 2
        // "unit\0" "mm\0"
        let bytes = [4, 2, b'u', b'n', b'i', b't', 0, b'm', b'm', 0];

        let attr = AdsAttribute::try_from_slice(&bytes).unwrap();
        assert_eq!(attr.name(), "unit");
        assert_eq!(attr.value(), "mm");
        assert_eq!(attr.wire_size(), 10);
    }

    #[test]
    fn parses_windows_1252_encoding() {
        // attribute 'unit' := '°C' (degree symbol is 0xB0 in Windows-1252)
        let bytes = [4, 2, b'u', b'n', b'i', b't', 0, 0xB0, b'C', 0];

        let attr = AdsAttribute::try_from_slice(&bytes).unwrap();
        assert_eq!(attr.value(), "°C");
    }

    #[test]
    fn roundtrip() {
        let original = AdsAttribute::new("DisplayMinValue", "0");
        let bytes = original.to_vec();
        let parsed = AdsAttribute::try_from_slice(&bytes).unwrap();
        assert_eq!(original, parsed);
    }

    #[test]
    fn writes_windows_1252_encoding() {
        let bytes = [4, 2, b'u', b'n', b'i', b't', 0, 0xB0, b'C', 0];
        let attr = AdsAttribute::try_from_slice(&bytes).unwrap();

        assert_eq!(attr.wire_size(), bytes.len());
        assert_eq!(attr.to_vec(), bytes);
    }

    #[test]
    fn every_character_comes_back_as_it_was_sent() {
        for character in 1..=255 {
            let bytes = [1, 1, character, 0, character, 0];
            let attr = AdsAttribute::try_from_slice(&bytes).unwrap();

            assert_eq!(attr.wire_size(), bytes.len(), "{character:#04x}");
            assert_eq!(attr.to_vec(), bytes, "{character:#04x}");
        }
    }

    /// `unit := °C` and `a := b`. The second one is only found if the size of the first is right.
    const TWO_ATTRIBUTES: [u8; 16] = [
        4, 2, b'u', b'n', b'i', b't', 0, 0xB0, b'C', 0, 1, 1, b'a', 0, b'b', 0,
    ];

    fn two_attributes() -> [AdsAttribute; 2] {
        [AdsAttribute::new("unit", "°C"), AdsAttribute::new("a", "b")]
    }

    /// An entry with empty texts: a header of `header_length` bytes with its flags at `flags_at`,
    /// then [`TWO_ATTRIBUTES`] and `rest`.
    fn entry(header_length: usize, flags_at: usize, flags: &[u8], rest: &[u8]) -> Vec<u8> {
        let mut entry = vec![0; header_length + 3];
        entry[flags_at..flags_at + flags.len()].copy_from_slice(flags);
        entry.extend(2u16.to_le_bytes());
        entry.extend(TWO_ATTRIBUTES);
        entry.extend(rest);
        let length = entry.len() as u32;
        entry[..4].copy_from_slice(&length.to_le_bytes());
        entry
    }

    #[test]
    fn a_type_finds_what_follows_an_attribute() {
        let flags = AdsTypeFlags::ATTRIBUTES.to_bytes();
        let bytes = entry(AdsTypeInfo::MIN_LENGTH, 28, &flags, &[]);
        let (info, _) = AdsTypeInfo::try_from_slice(&bytes).unwrap();

        assert_eq!(info.attributes(), two_attributes());
        assert_eq!(info.wire_size(), bytes.len());
        assert_eq!(info.to_vec(), bytes);
    }

    #[test]
    fn a_field_finds_what_follows_an_attribute() {
        let flags = AdsTypeFlags::ATTRIBUTES.to_bytes();
        let bytes = entry(AdsFieldInfo::MIN_LENGTH, 28, &flags, &[]);
        let (info, _) = AdsFieldInfo::try_from_slice(&bytes).unwrap();

        assert_eq!(info.attributes(), two_attributes());
        assert_eq!(info.wire_size(), bytes.len());
        assert_eq!(info.to_vec(), bytes);
    }

    #[test]
    fn a_symbol_finds_what_follows_an_attribute() {
        let flags = AdsSymbolFlags::ATTRIBUTES | AdsSymbolFlags::EXTENDED_FLAGS;
        let extended = 0x10u32.to_le_bytes();
        let bytes = entry(AdsSymbolInfo::MIN_LENGTH, 20, &flags.to_bytes(), &extended);
        let (info, _) = AdsSymbolInfo::try_from_slice(&bytes).unwrap();

        assert_eq!(info.attributes(), two_attributes());
        assert_eq!(info.extended_flags().unwrap().to_bytes(), extended);
    }

    #[test]
    fn a_method_finds_what_follows_an_attribute() {
        let flags = AdsMethodFlags::ATTRIBUTES.to_bytes();
        let bytes = entry(AdsMethodInfo::MIN_LENGTH, 44, &flags, &[]);
        let (info, _) = AdsMethodInfo::try_from_slice(&bytes).unwrap();

        assert_eq!(info.attributes(), two_attributes());
        assert_eq!(info.wire_size(), bytes.len());
        assert_eq!(info.to_vec(), bytes);
    }

    #[test]
    fn a_method_parameter_finds_what_follows_an_attribute() {
        let flags = AdsMethodParamFlags::ATTRIBUTES.to_bytes();
        let bytes = entry(AdsMethodParamInfo::MIN_LENGTH, 16, &flags, &[]);
        let (info, _) = AdsMethodParamInfo::try_from_slice(&bytes).unwrap();

        assert_eq!(info.attributes(), two_attributes());
        assert_eq!(info.wire_size(), bytes.len());
        assert_eq!(info.to_vec(), bytes);
    }

    #[test]
    fn an_enum_value_finds_what_follows_an_attribute() {
        // Length, length of the comment, number of attributes, comment
        let bytes = [&[21, 0, 0, 2, 0], &TWO_ATTRIBUTES[..]].concat();
        let mut info = AdsEnumInfo::new("A", [1]);
        info.extend_from_slice(&bytes).unwrap();

        assert_eq!(info.attributes(), two_attributes());
        assert_eq!(info.extended_wire_size(), bytes.len());
        assert_eq!(info.to_vec().1, bytes);
    }
}
