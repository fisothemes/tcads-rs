use super::error::AdsSymbolInfoError;
use super::wire;
use crate::{
    AdsAttribute, AdsRefactorInfo, AdsStringEncoding, AdsSymbol2Flags, AdsSymbolFlags, AdsTypeId,
    Guid, IndexGroup, IndexOffset,
};

/// Information about a TwinCAT ADS Symbol/variable.
///
/// # Wire Format
/// | Offset | Size | Field            | Description                                  |
/// |--------|------|------------------|----------------------------------------------|
/// | 0      | 4    | `entry_length`   | Total size including dynamic tail            |
/// | 4      | 4    | `index_group`    | Index Group (e.g. 0x4020 for %M)             |
/// | 8      | 4    | `index_offset`   | Index Offset within the group                |
/// | 12     | 4    | `size`           | Total byte size (0 = bit value)              |
/// | 16     | 4    | `data_type_id`   | AdsDataTypeId                                |
/// | 20     | 2    | `flags`          | Symbol flags ([`AdsSymbolFlags`])            |
/// | 22     | 2    | `reserved`       | Legacy array dimension count (always 0)      |
/// | 24     | 2    | `name_len`       | Length of symbol name excl. null             |
/// | 26     | 2    | `type_len`       | Length of type name excl. null               |
/// | 28     | 2    | `comment_len`    | Length of comment excl. null                 |
/// | 30     | dyn  | `Strings`        | Null-terminated, in the encoding of the PLC  |
/// | dyn    | dyn  | `type_guid`      | 16-byte GUID if flag is set                  |
/// | dyn    | dyn  | `Attributes`     | Prefixed by `u16` count if flag is set       |
/// | dyn    | dyn  | `extended_flags` | 4 bytes ([`AdsSymbol2Flags`]) if flag is set |
/// | dyn    | dyn  | `refactor_infos` | Chained [`AdsRefactorInfo`] if extended flag |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdsSymbolInfo {
    pub(super) index_group: IndexGroup,
    pub(super) index_offset: IndexOffset,
    pub(super) size: u32,
    pub(super) data_type_id: AdsTypeId,
    pub(super) flags: AdsSymbolFlags,
    #[serde(default)]
    pub(super) extended_flags: Option<AdsSymbol2Flags>,
    pub(super) name: String,
    pub(super) type_name: String,
    #[serde(default)]
    pub(super) comment: String,
    #[serde(default)]
    pub(super) guid: Option<Guid>,
    #[serde(default)]
    pub(super) attributes: Vec<AdsAttribute>,
    #[serde(default)]
    pub(super) refactor_infos: Vec<AdsRefactorInfo>,
    /// Zeros until the length is a multiple of 8.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) rest: Vec<u8>,
}

impl AdsSymbolInfo {
    /// Byte size of the fixed header.
    pub const MIN_LENGTH: usize = 30;

    /// The Index Group of the memory area where this symbol is located.
    pub fn index_group(&self) -> IndexGroup {
        self.index_group
    }
    /// The byte offset within the Index Group where this symbol starts.
    pub fn index_offset(&self) -> IndexOffset {
        self.index_offset
    }
    /// The byte size of this symbol's data (0 if it is a bit value).
    pub fn size(&self) -> u32 {
        self.size
    }
    /// The primitive data type identifier.
    pub fn data_type_id(&self) -> AdsTypeId {
        self.data_type_id
    }
    /// The standard symbol flags.
    pub fn flags(&self) -> AdsSymbolFlags {
        self.flags
    }
    /// The extended symbol flags (if present).
    pub fn extended_flags(&self) -> Option<AdsSymbol2Flags> {
        self.extended_flags
    }
    /// The full instance path of the symbol (e.g. `"MAIN.stMotor"`).
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The data type name of the symbol (e.g. `"ST_Motor"`).
    pub fn type_name(&self) -> &str {
        &self.type_name
    }
    /// The comment attached to the symbol in the PLC source code.
    pub fn comment(&self) -> &str {
        &self.comment
    }
    /// A unique identifier for the symbol's type, if available.
    pub fn guid(&self) -> Option<&Guid> {
        self.guid.as_ref()
    }
    /// Attributes and Pragmas attached to this symbol.
    pub fn attributes(&self) -> &[AdsAttribute] {
        &self.attributes
    }

    /// Returns the encoding that the variable is marked with, or `None` if it has no mark. Then the
    /// encoding of the PLC project applies, which is Windows-1252 unless
    /// [`is_utf8_encoded`](super::AdsSymbolUploadFlags::is_utf8_encoded) says otherwise.
    pub fn string_encoding(&self) -> Option<AdsStringEncoding> {
        AdsStringEncoding::from_attributes(self.attributes())
    }
    /// Refactoring history of this symbol.
    pub fn refactor_infos(&self) -> &[AdsRefactorInfo] {
        &self.refactor_infos
    }

    /// Serializes this symbol to a byte vector.
    ///
    /// `encoding` is the one of the PLC that the bytes are for. A character that it does not have becomes
    /// `?`.
    pub fn to_vec(&self, encoding: AdsStringEncoding) -> Vec<u8> {
        let texts = [self.name(), self.type_name(), self.comment()]
            .map(|text| wire::encode(text, wire::LONG, encoding));

        let mut buf = vec![0; 4]; // Add entry length later
        buf.extend(self.index_group.to_bytes());
        buf.extend(self.index_offset.to_bytes());
        buf.extend(self.size.to_le_bytes());
        buf.extend(self.data_type_id.to_bytes());
        buf.extend(self.flags.to_bytes());
        buf.extend([0; 2]); // Legacy array dimension count
        wire::put_lengths(&mut buf, &texts);
        wire::put_texts(&mut buf, &texts);
        if self.flags.has_type_guid() {
            buf.extend(self.guid.clone().unwrap_or_default().as_bytes());
        }
        if self.flags.has_attributes() {
            wire::put_attributes(&mut buf, &self.attributes, encoding);
        }
        if self.flags.has_extended_flags() {
            let extended = self.extended_flags.unwrap_or_default();
            buf.extend(extended.to_bytes());
            if extended.has_refactor_info() {
                buf.extend(AdsRefactorInfo::entries_to_vec(
                    &self.refactor_infos,
                    encoding,
                ));
            }
        }
        buf.extend(&self.rest);
        wire::put_entry_length(&mut buf);
        buf
    }

    /// Parses an [`AdsSymbolInfo`] from a byte slice. Returns it and the number of bytes consumed.
    ///
    /// `encoding` is how the PLC stores names, comments and attributes. You get it from
    /// [`AdsSymbolUploadInfo::text_encoding`](super::AdsSymbolUploadInfo::text_encoding). Text that is not
    /// valid UTF-8 is read as Windows-1252.
    pub fn try_from_slice(
        data: &[u8],
        encoding: AdsStringEncoding,
    ) -> Result<(Self, usize), AdsSymbolInfoError> {
        if data.len() < Self::MIN_LENGTH {
            return Err(AdsSymbolInfoError::TooShort {
                expected: Self::MIN_LENGTH,
                got: data.len(),
            });
        }

        let entry_length = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;

        if data.len() < entry_length {
            return Err(AdsSymbolInfoError::EntryLengthMismatch {
                expected: entry_length,
                got: data.len(),
            });
        }

        if entry_length < Self::MIN_LENGTH {
            return Err(AdsSymbolInfoError::TooShort {
                expected: Self::MIN_LENGTH,
                got: entry_length,
            });
        }

        let entry = &data[..entry_length];

        let index_group = IndexGroup::from_bytes([entry[4], entry[5], entry[6], entry[7]]);
        let index_offset = IndexOffset::from_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let size = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        let data_type_id = AdsTypeId::from([entry[16], entry[17], entry[18], entry[19]]);
        let flags = AdsSymbolFlags::from_bytes([entry[20], entry[21]]);
        // entry[22], entry[23] are reserved (legacy array dimension count)
        let name_length = u16::from_le_bytes([entry[24], entry[25]]) as usize;
        let type_name_length = u16::from_le_bytes([entry[26], entry[27]]) as usize;
        let comment_length = u16::from_le_bytes([entry[28], entry[29]]) as usize;

        let mut pos = Self::MIN_LENGTH;

        let name_end = pos + name_length + 1;
        let type_end = name_end + type_name_length + 1;
        let comment_end = type_end + comment_length + 1;

        if entry_length < comment_end {
            return Err(AdsSymbolInfoError::EntryLengthMismatch {
                expected: comment_end,
                got: entry_length,
            });
        }

        let name = wire::decode(&entry[pos..name_end - 1], encoding);
        let type_name = wire::decode(&entry[name_end..type_end - 1], encoding);
        let comment = wire::decode(&entry[type_end..comment_end - 1], encoding);

        pos = comment_end;

        let mut guid = None;
        if flags.has_type_guid() && pos + Guid::LENGTH <= entry_length {
            guid = Some(Guid::try_from_slice(&entry[pos..pos + Guid::LENGTH]).unwrap_or_default());
            pos += Guid::LENGTH;
        }

        let mut attributes = Vec::new();
        if flags.has_attributes() && pos + 2 <= entry_length {
            let attr_count = u16::from_le_bytes([entry[pos], entry[pos + 1]]) as usize;
            pos += 2;

            for _ in 0..attr_count {
                // Malformed attribute block, safely exit parsing
                let Ok((attr, length)) = AdsAttribute::try_from_slice(&entry[pos..], encoding)
                else {
                    break;
                };
                pos += length;
                attributes.push(attr);
            }
        }

        let mut extended_flags = None;
        let mut refactor_infos = Vec::new();

        if flags.has_extended_flags() && pos + 4 <= entry_length {
            let ext = AdsSymbol2Flags::from_bytes([
                entry[pos],
                entry[pos + 1],
                entry[pos + 2],
                entry[pos + 3],
            ]);
            extended_flags = Some(ext);
            pos += 4;

            if ext.has_refactor_info()
                && pos < entry_length
                && let Ok((infos, consumed)) = AdsRefactorInfo::parse_chain(&entry[pos..], encoding)
            {
                refactor_infos = infos;
                pos += consumed;
            }
        }

        if pos > entry_length {
            return Err(AdsSymbolInfoError::EntryLengthMismatch {
                expected: entry_length,
                got: pos,
            });
        }

        Ok((
            Self {
                index_group,
                index_offset,
                size,
                data_type_id,
                flags,
                extended_flags,
                name,
                type_name,
                comment,
                guid,
                attributes,
                refactor_infos,
                rest: entry[pos..].to_vec(),
            },
            entry_length,
        ))
    }
}

/// An iterator that safely consumes a contiguous byte blob of multiple TwinCAT ADS Symbol information
/// and parses then into [`AdsSymbolInfo`].
///
/// Because each Symbol Information has a dynamic length, this iterator lazily reads the length header
/// of the current entry, parses it, and advances the cursor to the exact start of the next entry.
///
/// # Fault Tolerance
///
/// If an individual Symbol Information fails to parse (yielding an `Err`), the iterator uses the
/// wire-format length header to safely skip the corrupted entry. Subsequent calls to `.next()` will
/// correctly align with the next valid Data Type in the stream.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AdsSymbolInfoIterator<'a> {
    data: &'a [u8],
    cursor: usize,
    encoding: AdsStringEncoding,
}

impl<'a> AdsSymbolInfoIterator<'a> {
    /// Creates a new borrowed iterator from a raw byte payload containing multiple symbol information.
    ///
    /// See [`AdsSymbolInfo::try_from_slice`] for the encoding.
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
    pub fn into_owned(self) -> AdsSymbolInfoIteratorOwned {
        AdsSymbolInfoIteratorOwned {
            buffer: self.data.into(),
            cursor: self.cursor,
            encoding: self.encoding,
        }
    }

    /// Creates an owned iterator by cloning the underlying slice.
    ///
    /// The iteration state (cursor position) is preserved in the cloned iterator.
    pub fn to_owned(&self) -> AdsSymbolInfoIteratorOwned {
        AdsSymbolInfoIteratorOwned {
            buffer: self.data.to_vec(),
            cursor: self.cursor,
            encoding: self.encoding,
        }
    }
}

impl<'a> Iterator for AdsSymbolInfoIterator<'a> {
    type Item = Result<AdsSymbolInfo, AdsSymbolInfoError>;

    fn next(&mut self) -> Option<Self::Item> {
        utils::parse_next_entry(self.data, &mut self.cursor, self.encoding)
    }
}

/// An owned iterator that lazily parses TwinCAT ADS Symbol information from a heap-allocated byte buffer.
///
/// This is highly efficient for large PLC memory blobs (which can exceed several megabytes).
/// The network payload is stored once, and heavy string decoding and struct allocations
/// only occur when `.next()` is called.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AdsSymbolInfoIteratorOwned {
    buffer: Vec<u8>,
    cursor: usize,
    encoding: AdsStringEncoding,
}

impl AdsSymbolInfoIteratorOwned {
    /// Creates a new owned iterator from a raw byte payload.
    ///
    /// See [`AdsSymbolInfo::try_from_slice`] for the encoding.
    pub fn new(buffer: Vec<u8>, encoding: AdsStringEncoding) -> Self {
        Self {
            buffer,
            cursor: 0,
            encoding,
        }
    }

    /// Returns a borrowed view of this iterator.
    ///
    /// The returned [`AdsSymbolInfoIterator`] shares the same cursor position. However, advancing
    /// the view will *not* advance the cursor of this owned iterator.
    pub fn as_view(&self) -> AdsSymbolInfoIterator<'_> {
        AdsSymbolInfoIterator {
            data: &self.buffer,
            cursor: self.cursor,
            encoding: self.encoding,
        }
    }
}

impl Iterator for AdsSymbolInfoIteratorOwned {
    type Item = Result<AdsSymbolInfo, AdsSymbolInfoError>;

    fn next(&mut self) -> Option<Self::Item> {
        utils::parse_next_entry(&self.buffer, &mut self.cursor, self.encoding)
    }
}

pub mod utils {
    use super::*;

    /// Shared logic for advancing a cursor and parsing a single [`AdsSymbolInfo`] from a blob.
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
    ) -> Option<Result<AdsSymbolInfo, AdsSymbolInfoError>> {
        if *cursor >= data.len() {
            return None;
        }

        if *cursor + 4 > data.len() {
            let err = AdsSymbolInfoError::TooShort {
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

        if entry_length < AdsSymbolInfo::MIN_LENGTH {
            let err = AdsSymbolInfoError::TooShort {
                expected: AdsSymbolInfo::MIN_LENGTH,
                got: entry_length,
            };
            *cursor = data.len(); // Poison iterator
            return Some(Err(err));
        }

        if entry_length > data.len() - *cursor {
            let err = AdsSymbolInfoError::EntryLengthMismatch {
                expected: entry_length,
                got: data.len() - *cursor,
            };
            *cursor = data.len(); // Poison iterator
            return Some(Err(err));
        }

        let entry_slice = &data[*cursor..*cursor + entry_length];
        *cursor += entry_length;

        Some(AdsSymbolInfo::try_from_slice(entry_slice, encoding).map(|(info, _)| info))
    }
}
