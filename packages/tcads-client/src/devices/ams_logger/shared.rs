use tcads_core::{AdsError, AmsLoggerMode};

/// The buffer size for reading a file name.
pub const MAX_PATH_LEN: u32 = 260;

/// Builds the write payload for an
/// [`AMS_LOGGER_MODE`](tcads_core::IndexOffset::AMS_LOGGER_MODE) request.
///
/// # Wire Format
///
/// | Offset | Size | Name          | Description                                    |
/// |--------|------|---------------|------------------------------------------------|
/// | 0      | 4    | `mode`        | [`AmsLoggerMode`]                              |
/// | 4      | dyn  | `config_path` | Configuration file to load, empty to keep the current settings. |
/// | dyn    | 1    | `0`           | Null terminator.                               |
pub fn build_mode_request(mode: AmsLoggerMode, config_path: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(AmsLoggerMode::LENGTH + config_path.len() + 1);
    data.extend_from_slice(&mode.to_bytes());
    data.extend_from_slice(config_path.as_bytes());
    data.push(0);
    data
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
    fn encodes_mode_and_path() {
        assert_eq!(
            build_mode_request(AmsLoggerMode::Run, "a.xml"),
            b"\x01\0\0\0a.xml\0"
        );
        assert_eq!(build_mode_request(AmsLoggerMode::Stop, ""), b"\x02\0\0\0\0");
    }
}
