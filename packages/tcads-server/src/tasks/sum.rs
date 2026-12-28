//! Turns the ReadWrite requests that carry sum commands into [`AdsRequest`]s.

use super::responder::{Responder, SumLayout};
use super::{AdsRequest, Registry};
use tcads_core::protocol::{AdsReadWriteRequest, AdsReadWriteResponseOwned};
use tcads_core::{
    AMS_FRAME_MAX_LEN, AdsNotificationHandle, AdsReturnCode, IndexGroup, SumAddNotificationRequest,
    SumReadRequest, SumReadWriteRequestOwned, SumWriteRequestOwned,
};

/// The ADS header, result code and length in front of the data of a ReadWrite response.
const RESPONSE_OVERHEAD: u64 = 40;

/// Parses a sum command, or returns the code to reject it with. `None` if `req` is an ordinary
/// ReadWrite request.
///
/// The index offset holds the number of items. The items' fixed-size parts come first, followed
/// by the data of all items.
pub(crate) fn to_request(
    req: &AdsReadWriteRequest<'_>,
    registry: &Registry,
) -> Option<Result<AdsRequest, AdsReturnCode>> {
    let count = u32::from(req.index_offset()) as usize;
    let data = req.data();

    let request = match req.index_group() {
        group @ (IndexGroup::SUM_READ | IndexGroup::SUM_READ_EX | IndexGroup::SUM_READ_EX2) => {
            read_items(data, count).map(|items| {
                let lengths: Vec<u32> = items.iter().map(SumReadRequest::length).collect();
                let layout = match group {
                    IndexGroup::SUM_READ => SumLayout::fixed(lengths),
                    IndexGroup::SUM_READ_EX => SumLayout::fixed_with_lengths(lengths),
                    _ => SumLayout::actual(lengths),
                };
                // The server fills these up to the requested lengths, so check them before a
                // small request can ask for a huge reply.
                if layout.fixed_size() + RESPONSE_OVERHEAD > AMS_FRAME_MAX_LEN as u64 {
                    return Err(AdsReturnCode::AdsErrDeviceInvalidSize);
                }
                Ok(AdsRequest::SumRead {
                    items,
                    responder: Responder::from_sum(req, registry.clone(), layout),
                })
            })
        }
        IndexGroup::SUM_WRITE => write_items(data, count).map(|items| {
            let layout = SumLayout::count(items.len());
            Ok(AdsRequest::SumWrite {
                items,
                responder: Responder::from_sum(req, registry.clone(), layout),
            })
        }),
        IndexGroup::SUM_READ_WRITE => read_write_items(data, count).map(|items| {
            let layout = SumLayout::count(items.len());
            Ok(AdsRequest::SumReadWrite {
                items,
                responder: Responder::from_sum(req, registry.clone(), layout),
            })
        }),
        IndexGroup::SUM_ADD_NOTIFICATION => add_notification_items(data, count).map(|items| {
            let layout = SumLayout::count(items.len());
            Ok(AdsRequest::SumAddNotification {
                items,
                responder: Responder::from_sum(req, registry.clone(), layout),
            })
        }),
        _ => return None,
    };

    Some(request.unwrap_or(Err(AdsReturnCode::AdsErrDeviceInvalidParm)))
}

/// Ends every subscription a sum delete names and answers it. Returns the subscriptions that
/// ended, or `None` if `req` is not a sum delete.
pub(crate) fn delete_notifications(
    req: &AdsReadWriteRequest<'_>,
    registry: &Registry,
) -> Option<Result<Vec<AdsRequest>, AdsReturnCode>> {
    if req.index_group() != IndexGroup::SUM_DELETE_NOTIFICATION {
        return None;
    }

    let count = u32::from(req.index_offset()) as usize;
    let Some((handles, _)) = split(req.data(), count, AdsNotificationHandle::LENGTH) else {
        return Some(Err(AdsReturnCode::AdsErrDeviceInvalidParm));
    };
    let handles: Vec<_> = handles
        .map(|b| AdsNotificationHandle::from_bytes([b[0], b[1], b[2], b[3]]))
        .collect();

    let client = *req.header().source();
    let ended = registry.unsubscribe_client_batch(&handles, client, |ended| {
        let codes: Vec<u8> = ended
            .iter()
            .flat_map(|ended| match ended {
                true => AdsReturnCode::Ok.to_bytes(),
                false => AdsReturnCode::AdsErrDeviceNotifyHndInvalid.to_bytes(),
            })
            .collect();
        AdsReadWriteResponseOwned::new(
            client,
            *req.header().target(),
            req.header().invoke_id(),
            AdsReturnCode::Ok,
            codes,
        )
        .into_frame()
    });

    Some(Ok(handles
        .into_iter()
        .zip(ended)
        .filter(|(_, ended)| *ended)
        .map(|(handle, _)| AdsRequest::NotificationClosed { handle, client })
        .collect()))
}

/// Splits `data` into `count` parts of `size` bytes and the rest. `None` if it is too short.
fn split(
    data: &[u8],
    count: usize,
    size: usize,
) -> Option<(impl ExactSizeIterator<Item = &[u8]>, &[u8])> {
    let (items, rest) = data.split_at_checked(count.checked_mul(size)?)?;
    Some((items.chunks_exact(size), rest))
}

/// Takes `len` bytes off the front of `data`.
fn take<'a>(data: &mut &'a [u8], len: u32) -> Option<&'a [u8]> {
    let (taken, rest) = data.split_at_checked(len as usize)?;
    *data = rest;
    Some(taken)
}

fn read_items(data: &[u8], count: usize) -> Option<Vec<SumReadRequest>> {
    let (items, _) = split(data, count, SumReadRequest::LENGTH)?;
    items
        .map(|item| SumReadRequest::try_from_slice(item).ok())
        .collect()
}

fn write_items(data: &[u8], count: usize) -> Option<Vec<SumWriteRequestOwned>> {
    let (items, mut rest) = split(data, count, SumWriteRequestOwned::HEADER_LENGTH)?;
    items
        .map(|item| {
            // Group, offset and length, the same layout as a read.
            let item = SumReadRequest::try_from_slice(item).ok()?;
            let data = take(&mut rest, item.length())?;
            Some(SumWriteRequestOwned::new(
                item.index_group(),
                item.index_offset(),
                data,
            ))
        })
        .collect()
}

fn read_write_items(data: &[u8], count: usize) -> Option<Vec<SumReadWriteRequestOwned>> {
    let (items, mut rest) = split(data, count, SumReadRequest::LENGTH + 4)?;
    items
        .map(|item| {
            // The same layout as a read, followed by the write length.
            let (item, write_length) = item.split_at(SumReadRequest::LENGTH);
            let item = SumReadRequest::try_from_slice(item).ok()?;
            let write_length = u32::from_le_bytes(write_length.try_into().ok()?);
            Some(SumReadWriteRequestOwned::new(
                item.index_group(),
                item.index_offset(),
                item.length(),
                take(&mut rest, write_length)?,
            ))
        })
        .collect()
}

fn add_notification_items(data: &[u8], count: usize) -> Option<Vec<SumAddNotificationRequest>> {
    let (items, _) = split(data, count, SumAddNotificationRequest::LENGTH)?;
    items
        .map(|item| SumAddNotificationRequest::try_from_slice(item).ok())
        .collect()
}
