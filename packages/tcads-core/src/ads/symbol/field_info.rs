use super::error::AdsTypeInfoError;
use super::{AdsArrayInfo, AdsAttribute, AdsStringEncoding, AdsTypeFlags, AdsTypeId, Guid, wire};

/// Type information about a specific member or variable instance within a parent
/// `Union`, `Struct`, or `Function Block`.
///
/// # Wire Format
///
/// | Offset | Size | Field             | Description                              |
/// |--------|------|-------------------|------------------------------------------|
/// | 0      | 4    | `entry_length`    | Total size including dynamic tail        |
/// | 16     | 4    | `size`            | Byte size of this specific field         |
/// | 20     | 4    | `offset`          | Relative byte offset in the parent type  |
/// | 24     | 4    | `type_id`         | Base type ID ([`AdsTypeId`])             |
/// | 28     | 4    | `flags`           | Field flags (e.g. Static, Property)      |
/// | 32     | 2    | `name_len`        | Length of name excl. null                |
/// | 34     | 2    | `type_len`        | Length of type_name excl. null           |
/// | 36     | 2    | `comment_len`     | Length of comment excl. null             |
/// | 38     | 2    | `array_dim_count` | Usually 0 for fields                     |
/// | 40     | 2    | `sub_item_count`  | Usually 0 for fields                     |
/// | 42     | dyn  | `Strings`         | Null-terminated, in the PLC's encoding   |
/// | dyn    | dyn  | `type_guid`       | 16-byte GUID if flag is set              |
/// | dyn    | dyn  | `Attributes`      | Prefixed by `u16` count if flag is set   |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdsFieldInfo {
    pub(super) version: u32,
    pub(super) hash_value: u32,
    pub(super) type_hash_value: u32,
    pub(super) size: u32,
    pub(super) offset: u32,
    pub(super) type_id: AdsTypeId,
    pub(super) flags: AdsTypeFlags,
    pub(super) name: String,
    #[serde(default)]
    pub(super) type_name: String,
    #[serde(default)]
    pub(super) comment: String,
    #[serde(default)]
    pub(super) guid: Option<Guid>,
    #[serde(default)]
    pub(super) attributes: Vec<AdsAttribute>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) copy_mask: Vec<u8>,
    /// What follows the attributes. We do not know any field that has something there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) rest: Vec<u8>,
}

impl AdsFieldInfo {
    /// Byte size of the fixed header.
    pub const MIN_LENGTH: usize = 42;

    /// Structure version.
    pub fn version(&self) -> u32 {
        self.version
    }
    /// Hash of this type for change detection, or getter code offset.
    pub fn hash_value(&self) -> u32 {
        self.hash_value
    }
    /// Hash of the base type, or setter code offset.
    pub fn type_hash_value(&self) -> u32 {
        self.type_hash_value
    }
    /// Byte size of the type. In bits if [`AdsTypeFlags::BIT_VALUES`] is set.
    pub fn size(&self) -> u32 {
        self.size
    }
    /// Byte offset of this field within its parent struct/function block/array.
    /// In bits if [`AdsTypeFlags::BIT_VALUES`] is set.
    /// Zero for root type entries.
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Primitive type identifier of the base or element type.
    pub fn data_type(&self) -> AdsTypeId {
        self.type_id
    }
    /// Type flags.
    pub fn flags(&self) -> AdsTypeFlags {
        self.flags
    }
    /// Returns `true` if every instance of the parent type stores its own value for this field.
    ///
    /// TwinCAT also lists static members and properties as fields. Their values are not part of
    /// an instance, so ignore their [`offset`](Self::offset): it is `0xFFFFFFFF` for a static
    /// member, and `0` for a property.
    pub fn is_stored(&self) -> bool {
        !self.flags.is_static() && !self.flags.is_prop_item()
    }
    /// The type or field name (e.g. `"UDINT"`, `"CycleTime"`, `"PLC.PlcTaskSystemInfo"`).
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The base or element type name (e.g. `"UDINT"` for an alias or reference to UDINT).
    /// Empty for primitive root types.
    pub fn type_name(&self) -> &str {
        &self.type_name
    }
    /// Optional comment from the PLC source.
    pub fn comment(&self) -> &str {
        &self.comment
    }
    /// 16-byte type GUID. Present when [`AdsTypeFlags::TYPE_GUID`] is set.
    pub fn guid(&self) -> Option<&Guid> {
        self.guid.as_ref()
    }
    /// Pragma key-value attributes. Non-empty when [`AdsTypeFlags::ATTRIBUTES`] is set.
    pub fn attributes(&self) -> &[AdsAttribute] {
        &self.attributes
    }

    /// Returns the encoding that the field is marked with, or `None` if it has no mark. Then the
    /// encoding of the PLC project applies, which is Windows-1252 unless
    /// [`is_utf8_encoded`](super::AdsSymbolUploadFlags::is_utf8_encoded) says otherwise.
    pub fn string_encoding(&self) -> Option<AdsStringEncoding> {
        AdsStringEncoding::from_attributes(self.attributes())
    }

    /// Serializes this field info to a byte vector.
    pub fn to_vec(&self, encoding: AdsStringEncoding) -> Vec<u8> {
        let texts = [self.name(), self.type_name(), self.comment()]
            .map(|text| wire::encode(text, wire::LONG, encoding));

        let mut buf = vec![0; 4]; // Add entry length later
        for number in [
            self.version,
            self.hash_value,
            self.type_hash_value,
            self.size,
            self.offset,
            self.type_id.into(),
            self.flags.bits(),
        ] {
            buf.extend(number.to_le_bytes());
        }
        wire::put_lengths(&mut buf, &texts);
        // Counts (Array/Sub-items are 0 for FieldInfo)
        buf.extend([0; 4]);
        wire::put_texts(&mut buf, &texts);
        if self.flags.has_type_guid() {
            buf.extend(self.guid.clone().unwrap_or_default().as_bytes());
        }
        if self.flags.has_copy_mask() {
            buf.extend(&self.copy_mask);
        }
        if self.flags.has_attributes() {
            wire::put_attributes(&mut buf, &self.attributes, encoding);
        }
        buf.extend(&self.rest);
        wire::put_entry_length(&mut buf);
        buf
    }

    /// Parses from a byte slice. Returns the field and the number of bytes consumed.
    pub fn try_from_slice(
        data: &[u8],
        encoding: AdsStringEncoding,
    ) -> Result<(Self, usize), AdsTypeInfoError> {
        let entry = wire::entry(data, Self::MIN_LENGTH)?;
        let entry_length = entry.len();

        let version = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
        let hash_value = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let type_hash_value = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        let size = u32::from_le_bytes([entry[16], entry[17], entry[18], entry[19]]);
        let offset = u32::from_le_bytes([entry[20], entry[21], entry[22], entry[23]]);
        let type_id = AdsTypeId::from([entry[24], entry[25], entry[26], entry[27]]);
        let flags = AdsTypeFlags::from([entry[28], entry[29], entry[30], entry[31]]);
        let name_length = u16::from_le_bytes([entry[32], entry[33]]) as usize;
        let type_name_length = u16::from_le_bytes([entry[34], entry[35]]) as usize;
        let comment_length = u16::from_le_bytes([entry[36], entry[37]]) as usize;
        let array_dim_count = u16::from_le_bytes([entry[38], entry[39]]) as usize;
        let sub_item_count = u16::from_le_bytes([entry[40], entry[41]]) as usize;

        let mut pos = Self::MIN_LENGTH;

        let name = wire::text(entry, &mut pos, name_length, encoding)?;
        let type_name = wire::text(entry, &mut pos, type_name_length, encoding)?;
        let comment = wire::text(entry, &mut pos, comment_length, encoding)?;

        // Skip array_infos
        // The array_infos count should be 0, but we're being cautious.
        pos += AdsArrayInfo::LENGTH * array_dim_count;

        // Skip sub_items this way because their length is dynamic.
        // For a field item the count should be 0, but we're being cautious.
        for _ in 0..sub_item_count {
            if pos + 4 > entry_length {
                break;
            }

            let sub_item_length =
                u32::from_le_bytes([entry[pos], entry[pos + 1], entry[pos + 2], entry[pos + 3]])
                    as usize;
            pos = pos.saturating_add(sub_item_length).min(entry_length);
        }

        let mut guid = None;
        if flags.has_type_guid() && pos + Guid::LENGTH <= entry_length {
            guid = Some(Guid::try_from_slice(&entry[pos..pos + Guid::LENGTH])?);
            pos += Guid::LENGTH;
        }

        let mut copy_mask = Vec::new();
        if flags.has_copy_mask() {
            copy_mask = wire::take(entry, &mut pos, size as usize)?.to_vec();
        }

        // Skip method_infos
        // Shouldn't be any, but we're being cautious again.
        if flags.has_method_infos() && pos + 2 <= entry_length {
            let method_count = u16::from_le_bytes([entry[pos], entry[pos + 1]]);
            pos += 2;
            for _ in 0..method_count {
                if pos + 4 > entry_length {
                    break;
                }
                let method_length = u32::from_le_bytes([
                    entry[pos],
                    entry[pos + 1],
                    entry[pos + 2],
                    entry[pos + 3],
                ]) as usize;
                pos = pos.saturating_add(method_length).min(entry_length);
            }
        }

        // Grab the attributes
        let mut attributes = Vec::new();
        if flags.has_attributes() && pos + 2 <= entry_length {
            let count = wire::count(entry, &mut pos)?;
            attributes = wire::attributes(entry, &mut pos, count, encoding)?;
        }

        // The methods were skipped, so the flag must not announce them
        let flags = flags - AdsTypeFlags::METHOD_INFOS;

        Ok((
            Self {
                version,
                hash_value,
                type_hash_value,
                size,
                offset,
                type_id,
                flags,
                name,
                type_name,
                comment,
                guid,
                attributes,
                copy_mask,
                rest: entry.get(pos..).unwrap_or_default().to_vec(),
            },
            entry_length,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: AdsStringEncoding = AdsStringEncoding::Windows1252;

    /// Captured bytes
    #[rustfmt::skip]
    fn complex_field_bytes() -> &'static [u8] {
        const BYTES: [u8; 147] = [
            147, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 56, 0, 0, 0, 19, 0, 0, 0,
            130, 16, 0, 0, 9, 0, 25, 0, 33, 0, 0, 0, 0, 0, 79, 117, 116, 70, 105, 101, 108, 100,
            50, 0, 84, 99, 50, 95, 83, 121, 115, 116, 101, 109, 46, 69, 95, 84, 99, 77, 101, 109,
            111, 114, 121, 65, 114, 101, 97, 0, 32, 84, 104, 105, 115, 32, 105, 115, 32, 97, 32,
            99, 111, 109, 109, 101, 110, 116, 32, 102, 111, 114, 32, 79, 117, 116, 70, 105, 101,
            108, 100, 50, 33, 0, 17, 70, 164, 80, 70, 136, 246, 162, 120, 191, 230, 194, 31, 223,
            55, 174, 1, 0, 11, 2, 104, 101, 108, 108, 111, 32, 116, 104, 101, 114, 101, 0, 52, 50, 0
        ];
        &BYTES
    }

    #[test]
    fn test_parse_complex_field_capture() {
        let data = complex_field_bytes();
        let (field, consumed) =
            AdsFieldInfo::try_from_slice(data, W).expect("Should parse complex field");

        assert_eq!(consumed, 147);
        assert_eq!(field.name(), "OutField2");
        assert_eq!(field.type_name(), "Tc2_System.E_TcMemoryArea");
        assert_eq!(field.comment(), " This is a comment for OutField2!");
        assert_eq!(field.offset(), 56);
        assert_eq!(field.size(), 4);

        // Flags check: 0x1082
        assert!(field.flags().has_attributes());
        assert!(field.flags().has_type_guid());

        // Attribute check
        assert_eq!(field.attributes().len(), 1);
        assert_eq!(field.attributes()[0].name(), "hello there");
        assert_eq!(field.attributes()[0].value(), "42");

        // GUID check
        assert!(field.guid().is_some());
    }

    #[test]
    fn test_complex_field_roundtrip() {
        let data = complex_field_bytes();
        let (field, _) = AdsFieldInfo::try_from_slice(data, W).unwrap();

        let serialized = field.to_vec(W);

        // Verify byte-for-byte symmetry
        assert_eq!(serialized, data);
    }
}
