use std::time::Duration;
use tcads_core::AdsError;

/// The buffer size for reading cycle times, enough for 256 contexts.
///
/// The target returns only the times it has, but rejects a buffer that is too small.
pub const CYCLE_TIMES_LEN: u32 = 256 * 4;

/// Decodes a [`DEVICE_CONTEXT_CYCLE_TIMES`](tcads_core::IndexOffset::DEVICE_CONTEXT_CYCLE_TIMES)
/// response: one little-endian `u32` in 100 ns for each context.
pub fn parse_cycle_times(data: &[u8]) -> crate::Result<Vec<Duration>> {
    let (times, rest) = data.as_chunks::<4>();

    if !rest.is_empty() {
        return Err(AdsError::UnexpectedDataLength {
            expected: times.len() * 4,
            got: data.len(),
        }
        .into());
    }

    Ok(times
        .iter()
        .map(|time| Duration::from_nanos(u64::from(u32::from_le_bytes(*time)) * 100))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cycle_times() {
        let data = [100_000u32.to_le_bytes(), 10_000u32.to_le_bytes()].concat();

        assert_eq!(
            parse_cycle_times(&data).unwrap(),
            [Duration::from_millis(10), Duration::from_millis(1)]
        );
        assert!(parse_cycle_times(&[]).unwrap().is_empty());
    }

    #[test]
    fn rejects_partial_cycle_time() {
        assert!(parse_cycle_times(&[0; 6]).is_err());
    }
}
