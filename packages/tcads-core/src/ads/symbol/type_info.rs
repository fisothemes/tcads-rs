use super::error::AdsTypeInfoError;
use super::{
    AdsArrayInfo, AdsAttribute, AdsEnumInfo, AdsFieldInfo, AdsMethodInfo, AdsRefactorInfo,
    AdsStringEncoding, AdsTypeFlags, AdsTypeId, Guid, wire,
};

/// Type information about a PLC data type such as primitives/scalars, structs, enums, arrays,
/// alias, function block, etc. Struct fields and function block members are represented as
/// [`AdsFieldInfo`] entries accessible via [`field_infos`](Self::field_infos).
///
/// # Wire Format
///
/// | Offset | Size | Field             | Description                                            |
/// |--------|------|-------------------|--------------------------------------------------------|
/// | 0      | 4    | `entry_length`    | Total size including dynamic tail                      |
/// | 4      | 4    | `version`         | Metadata version (usually 1)                           |
/// | 8      | 4    | `hash_value`      | Type hash for change detection                         |
/// | 12     | 4    | `type_hash_value` | Hash of the base type                                  |
/// | 16     | 4    | `size`            | Total byte size of the data type                       |
/// | 20     | 4    | `offset`          | Always 0 for root types (burned)                       |
/// | 24     | 4    | `type_id`         | Base type ID ([`AdsTypeId`])                           |
/// | 28     | 4    | `flags`           | Type flags ([`AdsTypeFlags`])                          |
/// | 32     | 2    | `name_len`        | Length of name excl. null                              |
/// | 34     | 2    | `type_len`        | Length of type_name excl. null                         |
/// | 36     | 2    | `comment_len`     | Length of comment excl. null                           |
/// | 38     | 2    | `array_dim_count` | Number of array dimensions                             |
/// | 40     | 2    | `field_count`     | Number of fields ([`AdsFieldInfo`])                    |
/// | 42     | dyn  | `Strings`         | Null-terminated, in the encoding of the PLC            |
/// | dyn    | dyn  | `array_infos`     | `array_dim_count` x [`AdsArrayInfo`]                   |
/// | dyn    | dyn  | `field_infos`     | `field_count` x [`AdsFieldInfo`] entries               |
/// | dyn    | dyn  | `type_guid`       | 16-byte GUID if flag is set                            |
/// | dyn    | dyn  | `method_infos`    | `u16` count + [`AdsMethodInfo`] entries if flag is set |
/// | dyn    | dyn  | `Attributes`      | Prefixed by `u16` count if flag is set                 |
/// | dyn    | dyn  | `enum_infos`      | `u16` count + [`AdsEnumInfo`] entries if flag is set   |
/// | dyn    | dyn  | `refactor_infos`  | Chained [`AdsRefactorInfo`] entries if flag is set     |
/// | dyn    | dyn  | remaining         | Extended flags, derefs, extended enum infos etc.       |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdsTypeInfo {
    pub(super) version: u32,
    pub(super) hash_value: u32,
    pub(super) type_hash_value: u32,
    pub(super) size: u32,
    pub(super) type_id: AdsTypeId,
    pub(super) flags: AdsTypeFlags,
    pub(super) name: String,
    #[serde(default)]
    pub(super) type_name: String,
    #[serde(default)]
    pub(super) comment: String,
    #[serde(default)]
    pub(super) array_infos: Vec<AdsArrayInfo>,
    #[serde(default)]
    pub(super) field_infos: Vec<AdsFieldInfo>,
    #[serde(default)]
    pub(super) guid: Option<Guid>,
    #[serde(default)]
    pub(super) method_infos: Vec<AdsMethodInfo>,
    #[serde(default)]
    pub(super) attributes: Vec<AdsAttribute>,
    #[serde(default)]
    pub(super) enum_infos: Vec<AdsEnumInfo>,
    #[serde(default)]
    pub(super) refactor_infos: Vec<AdsRefactorInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) copy_mask: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) extended_flags: Option<u32>,
    /// 16 bytes for each entry. We only keep them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) derefs: Vec<[u8; 16]>,
    /// What follows: the protection levels, and zeros until the length is a multiple of 8.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) rest: Vec<u8>,
}

impl AdsTypeInfo {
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
    /// Primitive type identifier of the base or element type.
    pub fn type_id(&self) -> AdsTypeId {
        self.type_id
    }
    /// Type flags.
    pub fn flags(&self) -> AdsTypeFlags {
        self.flags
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
    /// Array dimension bounds.
    pub fn array_infos(&self) -> &[AdsArrayInfo] {
        &self.array_infos
    }
    /// Struct/Union/Function Block fields.
    pub fn field_infos(&self) -> &[AdsFieldInfo] {
        &self.field_infos
    }
    /// 16-byte type GUID. Present when [`AdsTypeFlags::TYPE_GUID`] is set.
    pub fn guid(&self) -> Option<&Guid> {
        self.guid.as_ref()
    }
    /// RPC method info. Non-empty when [`AdsTypeFlags::METHOD_INFOS`] is set.
    pub fn method_infos(&self) -> &[AdsMethodInfo] {
        &self.method_infos
    }
    /// Pragma key-value attributes. Non-empty when [`AdsTypeFlags::ATTRIBUTES`] is set.
    pub fn attributes(&self) -> &[AdsAttribute] {
        &self.attributes
    }
    /// Enum info. Non-empty when [`AdsTypeFlags::ENUM_INFOS`] is set.
    pub fn enum_infos(&self) -> &[AdsEnumInfo] {
        &self.enum_infos
    }
    /// Refactoring history. Non-empty when [`AdsTypeFlags::REFACTOR_INFO`] is set.
    pub fn refactor_infos(&self) -> &[AdsRefactorInfo] {
        &self.refactor_infos
    }

    /// Serializes this type definition to a byte vector.
    ///
    /// `encoding` is the one of the PLC that the bytes are for. Then this returns the same bytes that
    /// [`try_from_slice`](Self::try_from_slice) has read.
    ///
    /// A character that the encoding does not have becomes `?`, and a text that is too long for its length
    /// field is cut off. An [`AdsTypeSet`](super::AdsTypeSet) returns an error for such a type instead.
    pub fn to_vec(&self, encoding: AdsStringEncoding) -> Vec<u8> {
        let texts = [self.name(), self.type_name(), self.comment()]
            .map(|text| wire::encode(text, wire::LONG, encoding));

        // Fixed header
        let mut buf = vec![0; 4]; // Add entry length later
        for number in [
            self.version,
            self.hash_value,
            self.type_hash_value,
            self.size,
            0, // Offset always 0
            self.type_id.into(),
            self.flags.bits(),
        ] {
            buf.extend(number.to_le_bytes());
        }
        wire::put_lengths(&mut buf, &texts);
        buf.extend((self.array_infos.len() as u16).to_le_bytes());
        buf.extend((self.field_infos.len() as u16).to_le_bytes());

        // Dynamic Section
        wire::put_texts(&mut buf, &texts);
        for array in &self.array_infos {
            buf.extend(array.to_bytes());
        }
        for field in &self.field_infos {
            buf.extend(field.to_vec(encoding));
        }

        // Optionals
        if self.flags.has_type_guid() {
            buf.extend(self.guid.clone().unwrap_or_default().as_bytes());
        }
        if self.flags.has_copy_mask() {
            buf.extend(&self.copy_mask);
        }
        if self.flags.has_method_infos() {
            buf.extend((self.method_infos.len() as u16).to_le_bytes());
            for method in &self.method_infos {
                buf.extend(method.to_vec(encoding));
            }
        }
        if self.flags.has_attributes() {
            wire::put_attributes(&mut buf, &self.attributes, encoding);
        }
        let enum_infos: Vec<_> = self.enum_infos.iter().map(|e| e.to_vec(encoding)).collect();
        if self.flags.has_enum_infos() {
            buf.extend((enum_infos.len() as u16).to_le_bytes());
            for (standard, _) in &enum_infos {
                buf.extend(standard);
            }
        }
        if self.flags.has_refactor_info() {
            buf.extend(AdsRefactorInfo::entries_to_vec(
                &self.refactor_infos,
                encoding,
            ));
        }
        if self.flags.has_extended_flags() {
            buf.extend(self.extended_flags.unwrap_or_default().to_le_bytes());
        }
        if self.flags.has_deref_infos() {
            buf.extend((self.derefs.len() as u16).to_le_bytes());
            buf.extend(self.derefs.iter().flatten());
        }
        if self.flags.has_extended_enum_infos() {
            for (_, extended) in &enum_infos {
                buf.extend(extended);
            }
        }
        buf.extend(&self.rest);
        wire::put_entry_length(&mut buf);
        buf
    }

    /// Parses an [`AdsTypeInfo`] from a byte slice. Returns it and the number of bytes consumed.
    ///
    /// `encoding` is how the PLC stores names, comments and attributes. You get it from
    /// [`AdsSymbolUploadInfo::text_encoding`](super::AdsSymbolUploadInfo::text_encoding). Text that is not
    /// valid UTF-8 is read as Windows-1252.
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
        // Skipped offset because it's always zero for a root type.
        let type_id = AdsTypeId::from([entry[24], entry[25], entry[26], entry[27]]);
        let flags = AdsTypeFlags::from([entry[28], entry[29], entry[30], entry[31]]);
        let name_length = u16::from_le_bytes([entry[32], entry[33]]) as usize;
        let type_name_length = u16::from_le_bytes([entry[34], entry[35]]) as usize;
        let comment_length = u16::from_le_bytes([entry[36], entry[37]]) as usize;
        let array_dim_count = u16::from_le_bytes([entry[38], entry[39]]) as usize;
        let field_count = u16::from_le_bytes([entry[40], entry[41]]) as usize;

        let mut pos = Self::MIN_LENGTH;

        let name = wire::text(entry, &mut pos, name_length, encoding)?;
        let type_name = wire::text(entry, &mut pos, type_name_length, encoding)?;
        let comment = wire::text(entry, &mut pos, comment_length, encoding)?;

        let mut array_infos = Vec::new();
        for _ in 0..array_dim_count {
            let bytes = wire::take(entry, &mut pos, AdsArrayInfo::LENGTH)?;
            array_infos.push(AdsArrayInfo::try_from_slice(bytes)?);
        }

        let mut field_infos = Vec::new();
        for _ in 0..field_count {
            let (sub_item, sub_item_entry_length) =
                AdsFieldInfo::try_from_slice(&entry[pos..], encoding)?;
            pos += sub_item_entry_length;
            field_infos.push(sub_item);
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

        let mut method_infos = Vec::new();
        if flags.has_method_infos() {
            let method_count = wire::count(entry, &mut pos)?;
            for _ in 0..method_count {
                if pos + 4 > entry_length {
                    break;
                }
                let (method, bytes_consumed) =
                    AdsMethodInfo::try_from_slice(&entry[pos..], encoding)?;
                pos += bytes_consumed;
                method_infos.push(method);
            }
        }

        let mut attributes = Vec::new();
        if flags.has_attributes() && pos + 2 <= entry_length {
            let count = wire::count(entry, &mut pos)?;
            attributes = wire::attributes(entry, &mut pos, count, encoding)?;
        }

        let mut enums = Vec::new();
        if flags.has_enum_infos() && pos + 2 <= entry_length {
            let enum_count = wire::count(entry, &mut pos)?;
            for _ in 0..enum_count {
                let (enum_info, bytes_consumed) =
                    AdsEnumInfo::try_from_slice(&entry[pos..], size as usize, encoding)?;
                pos += bytes_consumed;
                enums.push(enum_info);
                if pos >= entry_length {
                    break;
                }
            }
        }

        let mut refactor_infos = Vec::new();
        if flags.has_refactor_info() {
            let (infos, consumed) = AdsRefactorInfo::parse_chain(&entry[pos..], encoding)?;
            refactor_infos = infos;
            pos += consumed;
        }

        let mut extended_flags = None;
        if flags.has_extended_flags() {
            let bytes = wire::take(entry, &mut pos, 4)?;
            extended_flags = Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        }

        let mut derefs = Vec::new();
        if flags.has_deref_infos() {
            for _ in 0..wire::count(entry, &mut pos)? {
                let mut deref = [0; 16];
                deref.copy_from_slice(wire::take(entry, &mut pos, 16)?);
                derefs.push(deref);
            }
        }

        if flags.has_extended_enum_infos() {
            for enum_info in &mut enums {
                if pos + 4 <= entry_length {
                    let bytes_consumed = enum_info.extend_from_slice(&entry[pos..], encoding)?;
                    pos += bytes_consumed;
                }
            }
        }

        if pos > entry_length {
            return Err(AdsTypeInfoError::EntryLengthMismatch {
                expected: entry_length,
                got: pos,
            });
        }

        Ok((
            Self {
                version,
                hash_value,
                type_hash_value,
                size,
                type_id,
                flags,
                name,
                type_name,
                comment,
                array_infos,
                field_infos,
                guid,
                method_infos,
                attributes,
                enum_infos: enums,
                refactor_infos,
                copy_mask,
                extended_flags,
                derefs,
                rest: entry[pos..].to_vec(),
            },
            entry_length,
        ))
    }
}

/// An iterator that safely consumes a contiguous byte blob of multiple TwinCAT Data Types and
/// parses them into [`AdsTypeInfo`]s.
///
/// Because each Data Type has a dynamic length, this iterator lazily reads the length header
/// of the current entry, parses it, and advances the cursor to the exact start of the next entry.
///
/// # Fault Tolerance
///
/// If an individual Data Type fails to parse (yielding an `Err`), the iterator uses the wire-format
/// length header to safely skip the corrupted entry. Subsequent calls to `.next()` will correctly
/// align with the next valid Data Type in the stream.
pub struct AdsTypeInfoIterator<'a> {
    data: &'a [u8],
    cursor: usize,
    encoding: AdsStringEncoding,
}

impl<'a> AdsTypeInfoIterator<'a> {
    /// Creates a new borrowed iterator from a raw byte payload containing multiple Data Types.
    ///
    /// See [`AdsTypeInfo::try_from_slice`] for the encoding.
    pub fn new(data: &'a [u8], encoding: AdsStringEncoding) -> Self {
        Self {
            data,
            cursor: 0,
            encoding,
        }
    }

    /// Converts this borrowed iterator into an owned iterator by copying the underlying slice.
    ///
    /// The iteration state (cursor position) is preserved. Any elements already yielded
    /// by this iterator will not be yielded by the new owned iterator.
    pub fn into_owned(self) -> AdsTypeInfoIteratorOwned {
        AdsTypeInfoIteratorOwned {
            buffer: self.data.into(),
            cursor: self.cursor,
            encoding: self.encoding,
        }
    }

    /// Creates an owned iterator by cloning the underlying slice.
    ///
    /// The iteration state (cursor position) is preserved in the cloned iterator.
    pub fn to_owned(&self) -> AdsTypeInfoIteratorOwned {
        AdsTypeInfoIteratorOwned {
            buffer: self.data.to_vec(),
            cursor: self.cursor,
            encoding: self.encoding,
        }
    }
}

impl<'a> Iterator for AdsTypeInfoIterator<'a> {
    type Item = Result<AdsTypeInfo, AdsTypeInfoError>;

    fn next(&mut self) -> Option<Self::Item> {
        utils::parse_next_entry(self.data, &mut self.cursor, self.encoding)
    }
}

/// An owned iterator that lazily parses TwinCAT Data Types from a heap-allocated byte buffer.
///
/// This is highly efficient for large PLC memory blobs (which can exceed several megabytes).
/// The network payload is stored once, and heavy string decoding and struct allocations
/// only occur when `.next()` is called.
pub struct AdsTypeInfoIteratorOwned {
    buffer: Vec<u8>,
    cursor: usize,
    encoding: AdsStringEncoding,
}

impl AdsTypeInfoIteratorOwned {
    /// Creates a new owned iterator from a raw byte payload.
    ///
    /// See [`AdsTypeInfo::try_from_slice`] for the encoding.
    pub fn new(buffer: Vec<u8>, encoding: AdsStringEncoding) -> Self {
        Self {
            buffer,
            cursor: 0,
            encoding,
        }
    }

    /// Returns a borrowed view of this iterator.
    ///
    /// The returned [`AdsTypeInfoIterator`] shares the same cursor position. However, advancing
    /// the view will *not* advance the cursor of this owned iterator.
    pub fn as_view(&self) -> AdsTypeInfoIterator<'_> {
        AdsTypeInfoIterator {
            data: &self.buffer,
            cursor: self.cursor,
            encoding: self.encoding,
        }
    }
}

impl Iterator for AdsTypeInfoIteratorOwned {
    type Item = Result<AdsTypeInfo, AdsTypeInfoError>;

    fn next(&mut self) -> Option<Self::Item> {
        utils::parse_next_entry(&self.buffer, &mut self.cursor, self.encoding)
    }
}

pub mod utils {
    use super::*;

    /// Shared logic for advancing a cursor and parsing a single Data Type from a byte blob.
    ///
    /// # Behavior
    ///
    /// - If the buffer is severely truncated or lacks a length header, it poisons the cursor
    ///   to prevent infinite iteration loops.
    /// - If the length header is too small for an entry, it poisons the cursor too, because then
    ///   nobody knows where the next entry starts.
    /// - If the struct parser fails but the boundaries are intact, it yields an `Err` but safely
    ///   advances the cursor to the next struct.
    pub fn parse_next_entry(
        data: &[u8],
        cursor: &mut usize,
        encoding: AdsStringEncoding,
    ) -> Option<Result<AdsTypeInfo, AdsTypeInfoError>> {
        if *cursor >= data.len() {
            return None;
        }

        if *cursor + 4 > data.len() {
            let err = AdsTypeInfoError::TooShort {
                expected: *cursor + 4,
                got: data.len(),
            };
            *cursor = data.len(); // Poison iterator to prevent infinite loop
            return Some(Err(err));
        }

        let entry_length = u32::from_le_bytes([
            data[*cursor],
            data[*cursor + 1],
            data[*cursor + 2],
            data[*cursor + 3],
        ]) as usize;

        if entry_length < AdsTypeInfo::MIN_LENGTH {
            let err = AdsTypeInfoError::TooShort {
                expected: AdsTypeInfo::MIN_LENGTH,
                got: entry_length,
            };
            *cursor = data.len(); // Poison iterator
            return Some(Err(err));
        }

        if entry_length > data.len() - *cursor {
            let err = AdsTypeInfoError::EntryLengthMismatch {
                expected: entry_length,
                got: data.len() - *cursor,
            };
            *cursor = data.len(); // Poison iterator
            return Some(Err(err));
        }

        let entry_slice = &data[*cursor..*cursor + entry_length];

        *cursor += entry_length;

        Some(AdsTypeInfo::try_from_slice(entry_slice, encoding).map(|(info, _)| info))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const W: AdsStringEncoding = AdsStringEncoding::Windows1252;

    #[test]
    fn test_parse_array_of_byte() {
        let data = [
            96, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 17, 0, 0, 0,
            129, 0, 0, 0, 20, 0, 4, 0, 0, 0, 1, 0, 0, 0, 65, 82, 82, 65, 89, 32, 91, 48, 46, 46,
            55, 93, 32, 79, 70, 32, 66, 89, 84, 69, 0, 66, 89, 84, 69, 0, 0, 0, 0, 0, 0, 8, 0, 0,
            0, 133, 93, 86, 254, 123, 146, 8, 45, 16, 67, 18, 79, 95, 146, 30, 53, 0, 0, 0,
        ];

        let (info, consumed) = AdsTypeInfo::try_from_slice(&data, W).unwrap();

        assert_eq!(consumed, 96);
        assert_eq!(info.name(), "ARRAY [0..7] OF BYTE");
        assert_eq!(info.size(), 8);
        assert_eq!(info.array_infos().len(), 1);
        assert_eq!(info.array_infos()[0].element_count(), 8);

        assert_eq!(info.to_vec(W), data.to_vec());
    }

    #[test]
    fn test_parse_amsaddr_struct() {
        let data = [
            216, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 65, 0, 0, 0,
            129, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 2, 0, 65, 77, 83, 65, 68, 68, 82, 0, 0, 0, 74, 0,
            0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 17, 0, 0, 0, 130, 0,
            0, 0, 5, 0, 8, 0, 0, 0, 0, 0, 0, 0, 110, 101, 116, 73, 100, 0, 65, 77, 83, 78, 69, 84,
            73, 68, 0, 0, 149, 25, 7, 24, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 65, 69, 0, 0, 0, 1, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 6, 0, 0, 0, 18, 0, 0, 0, 130, 0, 0, 0, 4, 0,
            4, 0, 0, 0, 0, 0, 0, 0, 112, 111, 114, 116, 0, 87, 79, 82, 68, 0, 0, 149, 25, 7, 24, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 149, 25, 7, 24, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 66,
            0, 0, 0, 0, 0,
        ];

        let (info, consumed) = AdsTypeInfo::try_from_slice(&data, W).unwrap();

        assert_eq!(consumed, 216);
        assert_eq!(info.name(), "AMSADDR");
        assert_eq!(info.field_infos().len(), 2);

        // Check Field 1: netId
        let f1 = &info.field_infos()[0];
        assert_eq!(f1.name(), "netId");
        assert_eq!(f1.offset(), 0);
        assert_eq!(f1.size(), 6);

        // Check Field 2: port
        let f2 = &info.field_infos()[1];
        assert_eq!(f2.name(), "port");
        assert_eq!(f2.offset(), 6);
        assert_eq!(f2.size(), 2);

        assert_eq!(info.to_vec(W), data.to_vec());
    }
}
