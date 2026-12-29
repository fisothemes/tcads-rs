use tcads_core::AdsError;
use tcads_core::ads::AdsEtherCatError;

/// Parses a contiguous buffer with two bytes for each slave.
pub fn parse_pairs<T>(
    data: &[u8],
    parse: impl Fn([u8; 2]) -> Result<T, AdsEtherCatError>,
) -> crate::Result<Vec<T>> {
    let (pairs, rest) = data.as_chunks::<2>();

    if !rest.is_empty() {
        return Err(AdsError::UnexpectedDataLength {
            expected: data.len() + 1,
            got: data.len(),
        }
        .into());
    }

    pairs
        .iter()
        .map(|pair| Ok(parse(*pair).map_err(AdsError::from)?))
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pairs() {
        let parse = |data| parse_pairs(data, |pair| Ok(u16::from_le_bytes(pair)));
        assert_eq!(parse(&[0xE9, 0x03, 0xEA, 0x03]).unwrap(), [1001, 1002]);
        assert!(parse(&[]).unwrap().is_empty());
        assert!(parse(&[1, 2, 3]).is_err());
    }

    #[test]
    fn decodes_u16() {
        assert_eq!(decode_u16_le(&[2, 1]).unwrap(), 0x0102);
        assert!(decode_u16_le(&[2]).is_err());
    }
}
