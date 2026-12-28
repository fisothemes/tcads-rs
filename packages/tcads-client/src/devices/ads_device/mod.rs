#[cfg(feature = "blocking")]
pub mod blocking;
#[cfg(feature = "tokio")]
pub mod tokio;

use tcads_core::{AMS_FRAME_MAX_LEN, AdsHeader};

/// The most data that fits in one message, next to the headers of the largest request.
const MAX_DATA_LEN: usize = AMS_FRAME_MAX_LEN - AdsHeader::LENGTH - 16;

/// Checks that `len` bytes of data fit in one message.
fn check_data_len(len: usize) -> crate::Result<()> {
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
