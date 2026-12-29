use tcads_core::IndexOffset;

/// The buffer size for reading a description.
pub const MAX_INFO_LEN: u32 = 1024;

/// The buffer size for listing objects, enough for every index there can be.
pub const MAX_LIST_LEN: u32 = 2 * (u16::MAX as u32 + 1);

/// Builds the index offset that addresses an entry of the object dictionary.
///
/// # Wire Format
///
/// | Bits  | Name       | Description                                                       |
/// |-------|------------|-------------------------------------------------------------------|
/// | 0-7   | `subindex` | Subindex of the entry.                                            |
/// | 8     | `complete` | [`COE_COMPLETE_ACCESS`](IndexOffset::COE_COMPLETE_ACCESS)         |
/// | 16-31 | `index`    | Index of the object, or the list for a request that lists objects. |
pub fn entry_offset(index: u16, subindex: u8) -> IndexOffset {
    IndexOffset::new(u32::from(index) << 16 | u32::from(subindex))
}

/// Decodes a list of objects: their number, then the index of each.
///
/// Beckhoff documents the number as one higher than it is, so it is not used.
pub fn parse_object_list(data: &[u8]) -> Vec<u16> {
    data.as_chunks::<2>()
        .0
        .iter()
        .skip(1)
        .map(|index| u16::from_le_bytes(*index))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_entry_offset() {
        // The example from Beckhoff's documentation.
        assert_eq!(entry_offset(0x1601, 1).as_u32(), 0x1601_0001);
        assert_eq!(entry_offset(0xFFFF, 0xFF).as_u32(), 0xFFFF_00FF);
        assert_eq!(
            (entry_offset(0x1018, 0) | IndexOffset::COE_COMPLETE_ACCESS).as_u32(),
            0x1018_0100
        );
    }

    #[test]
    fn parses_object_list() {
        assert_eq!(
            parse_object_list(&[2, 0, 0x00, 0x10, 0x18, 0x10]),
            [0x1000, 0x1018]
        );
        assert!(parse_object_list(&[0, 0]).is_empty());
        assert!(parse_object_list(&[]).is_empty());
    }
}
