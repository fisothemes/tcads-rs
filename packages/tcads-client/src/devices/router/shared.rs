use tcads_core::AdsError;

/// Adds room for entries that are registered between reading their number and reading them.
pub fn with_spare(count: u32) -> u32 {
    count.saturating_add(16)
}

/// The length of a read that returns up to `count` entries of `entry_len` bytes.
pub fn read_len(count: u32, entry_len: usize) -> crate::Result<u32> {
    let size = u64::from(count) * entry_len as u64;
    size.try_into().map_err(|_| crate::Error::TooLarge {
        size,
        max: u32::MAX.into(),
    })
}

/// Parses a contiguous buffer of back-to-back entries of `entry_len` bytes.
pub fn parse_entries<T>(
    data: &[u8],
    entry_len: usize,
    parse: impl Fn(&[u8]) -> Result<T, AdsError>,
) -> crate::Result<Vec<T>> {
    let entries = data.chunks_exact(entry_len);

    if !entries.remainder().is_empty() {
        return Err(AdsError::UnexpectedDataLength {
            expected: data.len() + (entry_len - entries.remainder().len()),
            got: data.len(),
        }
        .into());
    }

    entries.map(|entry| Ok(parse(entry)?)).collect()
}

/// Decodes a little-endian `u32` from the start of `data`.
pub fn decode_u32_le(data: &[u8]) -> crate::Result<u32> {
    if data.len() != 4 {
        return Err(AdsError::UnexpectedDataLength {
            expected: 4,
            got: data.len(),
        }
        .into());
    }

    Ok(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries() {
        let entries = parse_entries(&[1, 2, 3, 4], 2, |e| Ok(e[0])).unwrap();
        assert_eq!(entries, [1, 3]);
        assert!(parse_entries(&[], 2, |e| Ok(e[0])).unwrap().is_empty());
    }

    #[test]
    fn rejects_partial_entry() {
        assert!(matches!(
            parse_entries(&[1, 2, 3], 2, |e| Ok(e[0])),
            Err(crate::Error::AdsError(AdsError::UnexpectedDataLength {
                expected: 4,
                got: 3
            }))
        ));
    }

    #[test]
    fn read_len_rejects_overflow() {
        assert_eq!(read_len(2, 48).unwrap(), 96);
        assert!(read_len(u32::MAX, 48).is_err());
    }
}
