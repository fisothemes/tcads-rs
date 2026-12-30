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

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::*;
    use crate::tasks::test_util::{Connection, client, sum};
    use tcads_core::protocol::AdsReadWriteResponse;

    fn item(length: u32) -> [u8; SumReadRequest::LENGTH] {
        SumReadRequest::new(1.into(), 2.into(), length).to_bytes()
    }

    #[test]
    fn the_data_of_the_items_follows_after_all_items() {
        let data = [&item(2)[..], &item(3), &[1, 2, 3, 4, 5]].concat();
        let items = write_items(&data, 2).unwrap();
        assert_eq!(items[0].data(), [1, 2]);
        assert_eq!(items[1].data(), [3, 4, 5]);
        assert_eq!(items[1].index_group(), 1.into());

        // The length to read, then the length to write.
        let data = [&item(8)[..], &[2, 0, 0, 0], &[1, 2]].concat();
        let items = read_write_items(&data, 1).unwrap();
        assert_eq!(
            (items[0].read_length(), items[0].write_data()),
            (8, &[1, 2][..])
        );
    }

    #[test]
    fn missing_data_makes_a_sum_command_invalid() {
        assert!(read_items(&item(4), 2).is_none());
        assert!(write_items(&[&item(2)[..], &[1]].concat(), 1).is_none());
        assert!(read_write_items(&[&item(8)[..], &[2, 0, 0, 0, 1]].concat(), 1).is_none());
        assert!(add_notification_items(&[0; 10], 1).is_none());
        // A count that would overflow.
        assert!(split(&[], usize::MAX, 12).is_none());

        for group in [
            IndexGroup::SUM_READ,
            IndexGroup::SUM_WRITE,
            IndexGroup::SUM_READ_WRITE,
            IndexGroup::SUM_ADD_NOTIFICATION,
            IndexGroup::SUM_DELETE_NOTIFICATION,
        ] {
            let connection = Connection::new();
            assert!(
                connection
                    .receive(&sum(group, u32::MAX, &[0; 4]))
                    .is_empty()
            );
            let invalid = AdsReturnCode::AdsErrDeviceInvalidParm;
            connection.assert_refused(client(1), 1, invalid);
        }
    }

    /// A small request must not make the server build a huge answer.
    #[test]
    fn an_answer_that_would_not_fit_in_a_frame_is_refused() {
        let connection = Connection::new();
        let data = item(AMS_FRAME_MAX_LEN as u32 / 2).repeat(2);
        assert!(
            connection
                .receive(&sum(IndexGroup::SUM_READ, 2, &data))
                .is_empty()
        );
        let too_large = AdsReturnCode::AdsErrDeviceInvalidSize;
        connection.assert_refused(client(1), 1, too_large);

        // Here the size depends on the data of the server.
        let request = connection.request(&sum(IndexGroup::SUM_READ_EX2, 2, &data));
        assert!(matches!(request, AdsRequest::SumRead { items, .. } if items.len() == 2));
    }

    #[test]
    fn other_index_groups_are_ordinary_requests() {
        let connection = Connection::new();
        assert!(matches!(
            connection.request(&sum(0xF003.into(), 0, b"MAIN.a")),
            AdsRequest::ReadWrite { data, read_length: 1024, .. } if data == b"MAIN.a"
        ));
    }

    #[test]
    fn a_sum_delete_ends_the_subscriptions_of_its_client() {
        let connection = Connection::new();
        let (own, other) = (
            connection.subscribe(client(1)),
            connection.subscribe(client(2)),
        );
        let handles = [own.handle(), other.handle()].map(|handle| handle.to_bytes());
        let request = sum(IndexGroup::SUM_DELETE_NOTIFICATION, 2, &handles.concat());

        assert!(matches!(
            connection.request(&request),
            AdsRequest::NotificationClosed { handle, client: c }
                if handle == own.handle() && c == client(1)
        ));
        let frame = connection.answer();
        let codes = [
            AdsReturnCode::Ok.to_bytes(),
            AdsReturnCode::AdsErrDeviceNotifyHndInvalid.to_bytes(),
        ];
        let response = AdsReadWriteResponse::try_from(&frame).unwrap();
        assert_eq!(response.data(), codes.concat());
        assert!(!own.is_open() && other.is_open());
    }
}
