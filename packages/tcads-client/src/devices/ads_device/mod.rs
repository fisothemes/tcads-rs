#[cfg(feature = "blocking")]
pub mod blocking;
#[cfg(feature = "tokio")]
pub mod tokio;

use tcads_core::{AMS_FRAME_MAX_LEN, AdsHeader};

/// The most data that fits in one message, next to the headers of the largest request.
const MAX_DATA_LEN: usize = AMS_FRAME_MAX_LEN - AdsHeader::LENGTH - 16;

/// Checks that `len` bytes of data fit in one message.
pub(in crate::devices) fn check_data_len(len: usize) -> crate::Result<()> {
    if len > MAX_DATA_LEN {
        return Err(crate::Error::TooLarge {
            size: len as u64,
            max: MAX_DATA_LEN as u64,
        });
    }
    Ok(())
}

/// The read length of a sum request: a result and a length for each item, and its data.
fn sum_read_len(items: usize, data_len: u64) -> crate::Result<u32> {
    let size = items as u64 * 8 + data_len;
    size.try_into().map_err(|_| crate::Error::TooLarge {
        size,
        max: u32::MAX.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn data_must_fit_in_one_frame() {
        assert!(check_data_len(MAX_DATA_LEN).is_ok());
        assert!(matches!(
            check_data_len(MAX_DATA_LEN + 1),
            Err(Error::TooLarge { size, max }) if size == max + 1
        ));
    }

    #[test]
    fn a_sum_reply_has_eight_bytes_for_each_item() {
        assert_eq!(sum_read_len(0, 0).unwrap(), 0);
        assert_eq!(sum_read_len(3, 100).unwrap(), 124);
    }

    #[test]
    fn a_sum_reply_that_is_too_long_is_an_error() {
        let max = u64::from(u32::MAX);
        assert_eq!(sum_read_len(1, max - 8).unwrap(), u32::MAX);
        assert!(matches!(
            sum_read_len(1, max - 7),
            Err(Error::TooLarge { size, .. }) if size == max + 1
        ));
    }
}
