use tcads_core::AdsError;

/// The buffer size for reading the name of a device.
pub const MAX_NAME_LEN: u32 = 1024;

/// The length of a read that returns the IDs of up to `count` devices.
pub fn ids_len(count: u32) -> crate::Result<u32> {
    let size = 2 + u64::from(count) * 2;
    size.try_into().map_err(|_| crate::Error::TooLarge {
        size,
        max: u32::MAX.into(),
    })
}

/// Parses the answer to an [`IO_DEVICE_IDS`](tcads_core::IndexOffset::IO_DEVICE_IDS) read.
///
/// # Wire Format
///
/// | Offset | Size | Name    | Description                 |
/// |--------|------|---------|-----------------------------|
/// | 0      | 2    | `count` | Number of devices.          |
/// | 2      | dyn  | `ids`   | A `u16` ID for each device. |
pub fn parse_device_ids(data: &[u8]) -> crate::Result<Vec<u16>> {
    let err = |expected| AdsError::UnexpectedDataLength {
        expected,
        got: data.len(),
    };

    let (count, ids) = data.split_first_chunk::<2>().ok_or_else(|| err(2))?;
    let len = usize::from(u16::from_le_bytes(*count)) * 2;
    let ids = ids.get(..len).ok_or_else(|| err(2 + len))?;

    Ok(ids
        .as_chunks::<2>()
        .0
        .iter()
        .map(|id| u16::from_le_bytes(*id))
        .collect())
}

/// Decodes the text before the first null, or all of `data` if there is none.
pub fn c_string(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// Decodes a little-endian `u16` from the start of `data`.
pub fn decode_u16_le(data: &[u8]) -> crate::Result<u16> {
    let data = data
        .try_into()
        .map_err(|_| AdsError::UnexpectedDataLength {
            expected: 2,
            got: data.len(),
        })?;

    Ok(u16::from_le_bytes(data))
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
    fn parses_device_ids() {
        assert_eq!(parse_device_ids(&[2, 0, 1, 0, 5, 0]).unwrap(), [1, 5]);
        assert!(parse_device_ids(&[0, 0]).unwrap().is_empty());
    }

    #[test]
    fn rejects_missing_device_ids() {
        assert!(parse_device_ids(&[]).is_err());
        assert!(matches!(
            parse_device_ids(&[2, 0, 1, 0]),
            Err(crate::Error::AdsError(AdsError::UnexpectedDataLength {
                expected: 6,
                got: 4
            }))
        ));
    }
}
