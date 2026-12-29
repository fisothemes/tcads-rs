use crate::notification::AdsNotification;
use std::sync::atomic::{AtomicU64, Ordering};
use tcads_core::ads::AdsEventError;
use tcads_core::{AdsError, AdsEvent, AdsEventArgument, AdsEventChange};

/// The buffer size for notifications, the same as Beckhoff's client uses.
pub const MAX_NOTIFICATION_LEN: u32 = 8192;

/// The buffer size for reading the active alarms.
pub const MAX_ALARMS_LEN: u32 = 64 * 1024;

/// The buffer size for reading a text, the same as Beckhoff's client uses.
pub const MAX_TEXT_LEN: u32 = 2064;

/// The type of a request for logged events.
const GET_LOGGED_EVENTS: u16 = 200;
/// The type of a request for the text of an event.
const GET_TEXT: u16 = 100;
/// The type of a request that sends a message.
const SEND_MESSAGE: u16 = 800;

/// The buffer size for reading up to `max` logged events, the same as Beckhoff's client uses.
pub fn logged_events_len(max: u32) -> u32 {
    max.saturating_mul(1024).saturating_add(32)
}

/// Decodes a notification. Returns `None` if it has no event, such as a heartbeat.
///
/// `missed` collects how many samples were dropped before the ones without an event, so that the next
/// event can report them.
pub fn decode(
    notification: AdsNotification,
    missed: &AtomicU64,
) -> crate::Result<Option<AdsNotification<AdsEventChange>>> {
    // The device ended the subscription.
    if notification.value().is_empty() {
        return Err(crate::Error::Disconnected);
    }

    missed.fetch_add(notification.missed(), Ordering::Relaxed);

    Ok(AdsEventChange::try_from_slice(notification.value())
        .map_err(AdsError::from)?
        .map(|change| {
            notification
                .map(|_| change)
                .with_missed(missed.swap(0, Ordering::Relaxed))
        }))
}

/// Puts the header in front of a request.
///
/// # Wire Format
///
/// | Offset | Size | Name     | Description                                      |
/// |--------|------|----------|--------------------------------------------------|
/// | 0      | 4    | `1`      | Version.                                         |
/// | 4      | 4    | `type`   | Type of the request. An answer has the next one. |
/// | 8      | 4    | `length` | Length of `data` in bytes.                       |
/// | 12     | dyn  | `data`   | Data of the request.                             |
fn build_request(request_type: u16, data: &[u8]) -> Vec<u8> {
    let mut request = Vec::with_capacity(AdsEventChange::HEADER_LENGTH + data.len());
    request.extend_from_slice(&1u32.to_le_bytes());
    request.extend_from_slice(&u32::from(request_type).to_le_bytes());
    request.extend_from_slice(&(data.len() as u32).to_le_bytes());
    request.extend_from_slice(data);
    request
}

/// Builds the write payload that sends a message.
pub fn build_send_request(message: &AdsEvent) -> Vec<u8> {
    build_request(SEND_MESSAGE, &message.to_bytes())
}

/// Builds the write payload that reads up to `max` logged events.
pub fn build_logged_events_request(max: u32) -> Vec<u8> {
    build_request(GET_LOGGED_EVENTS, &max.to_le_bytes())
}

/// Builds the write payload that reads the text of an event.
///
/// # Wire Format
///
/// The part after the header. Positions count from its start.
///
/// | Offset | Size | Name                | Description                            |
/// |--------|------|---------------------|----------------------------------------|
/// | 0      | 4    | `0`                 | Unknown.                               |
/// | 4      | 4    | `language`          | Windows language ID.                   |
/// | 8      | 16   | `class`             | ID of the event class.                 |
/// | 24     | 4    | `id`                | ID of the event.                       |
/// | 28     | 4    | `alarm_id`          | `0` for a message.                     |
/// | 32     | 4    | `argument_count`    | Number of arguments.                   |
/// | 36     | 8    | `types`             | Position and length of the types.      |
/// | 44     | 8    | `values`            | Position and length of the values.     |
/// | 52     | dyn  |                     | The types, then the values.            |
pub fn build_text_request(event: &AdsEvent, language: u32) -> Vec<u8> {
    const LENGTH: u32 = 52;
    let (types, values) = AdsEventArgument::encode_all(event.arguments());
    let types_len = types.len() as u32;

    let mut data = Vec::with_capacity(LENGTH as usize + types.len() + values.len());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&language.to_le_bytes());
    data.extend_from_slice(event.class().as_bytes());
    for value in [
        event.id(),
        event.alarm_id(),
        types_len / 2,
        LENGTH,
        types_len,
        LENGTH + types_len,
        values.len() as u32,
    ] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(&types);
    data.extend_from_slice(&values);

    build_request(GET_TEXT, &data)
}

fn u32_at(data: &[u8], position: usize) -> Result<u32, AdsEventError> {
    let too_short = AdsEventError::TooShort {
        expected: position + 4,
        got: data.len(),
    };
    let bytes = data.get(position..position + 4).ok_or(too_short)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn slice(data: &[u8], position: usize, length: u32) -> Result<&[u8], AdsEventError> {
    let end = position.saturating_add(length as usize);
    data.get(position..end).ok_or(AdsEventError::TooShort {
        expected: end,
        got: data.len(),
    })
}

/// Checks the header of an answer, see [`build_request`], and returns the data after it.
fn parse_answer(data: &[u8], request_type: u16) -> Result<&[u8], AdsEventError> {
    let expected = request_type + 1;
    let got = u32_at(data, 4)? as u16;

    if got != expected {
        return Err(AdsEventError::UnexpectedAnswer { expected, got });
    }

    slice(data, AdsEventChange::HEADER_LENGTH, u32_at(data, 8)?)
}

/// Parses the answer to a request for active alarms.
///
/// # Wire Format
///
/// | Offset | Size | Name     | Description                    |
/// |--------|------|----------|--------------------------------|
/// | 0      | 4    |          | Not used.                      |
/// | 4      | 4    | `count`  | Number of alarms.              |
/// | 8      | 4    | `length` | Length of `alarms` in bytes.   |
/// | 12     | dyn  | `alarms` | The alarms.                    |
/// | dyn    | 4    |          | Not used.                      |
pub fn parse_active_alarms(data: &[u8]) -> crate::Result<Vec<AdsEvent>> {
    let parse = || AdsEvent::try_list_from_slice(slice(data, 12, u32_at(data, 8)?)?);
    Ok(parse().map_err(AdsError::from)?)
}

/// Parses the answer to a request for logged events.
///
/// # Wire Format
///
/// The part after the header, see [`build_request`].
///
/// | Offset | Size | Name       | Description                    |
/// |--------|------|------------|--------------------------------|
/// | 0      | 4    | `0`        | Unknown.                       |
/// | 4      | 4    | `count`    | Number of events.              |
/// | 8      | 4    | `position` | Position of `events`, `16`.    |
/// | 12     | 4    | `length`   | Length of `events` in bytes.   |
/// | dyn    | dyn  | `events`   | The events.                    |
pub fn parse_logged_events(data: &[u8]) -> crate::Result<Vec<AdsEvent>> {
    let parse = || {
        let data = parse_answer(data, GET_LOGGED_EVENTS)?;
        AdsEvent::try_list_from_slice(slice(data, u32_at(data, 8)? as usize, u32_at(data, 12)?)?)
    };
    Ok(parse().map_err(AdsError::from)?)
}

/// Parses the answer to a request for the text of an event.
///
/// # Wire Format
///
/// The part after the header, see [`build_request`].
///
/// | Offset | Size | Name       | Description                            |
/// |--------|------|------------|----------------------------------------|
/// | 0      | 8    | `0`        | Unknown.                               |
/// | 8      | 4    | `position` | Position of `text`, `16`.              |
/// | 12     | 4    | `length`   | Length of `text` with its terminator.  |
/// | dyn    | dyn  | `text`     | Null-terminated text.                  |
pub fn parse_text(data: &[u8]) -> crate::Result<String> {
    let parse = || {
        let data = parse_answer(data, GET_TEXT)?;
        slice(data, u32_at(data, 8)? as usize, u32_at(data, 12)?)
    };
    let text = parse().map_err(AdsError::from)?;
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    Ok(String::from_utf8_lossy(&text[..end]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::{AdsEventSeverity, Guid, WindowsFileTime};

    fn event() -> AdsEvent {
        AdsEvent::new_message(Guid::new([7; 16]), 2, AdsEventSeverity::Info)
            .with_arguments([AdsEventArgument::I32(42), AdsEventArgument::Bool(true)])
    }

    #[test]
    fn next_event_reports_samples_dropped_before_a_heartbeat() {
        let notification = |data: Vec<u8>, missed| {
            AdsNotification::new(WindowsFileTime::from(1), data).with_missed(missed)
        };
        let heartbeat = [1, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].to_vec();
        let message = build_request(0, &event().to_bytes());
        let missed = AtomicU64::new(0);

        assert_eq!(decode(notification(heartbeat, 3), &missed).unwrap(), None);

        let change = decode(notification(message.clone(), 2), &missed).unwrap();
        let change = change.unwrap();
        assert_eq!(change.missed(), 5);
        assert_eq!(change.value().event(), &event());

        let change = decode(notification(message, 0), &missed).unwrap();
        assert_eq!(change.unwrap().missed(), 0);
        assert!(matches!(
            decode(notification(Vec::new(), 0), &missed),
            Err(crate::Error::Disconnected)
        ));
    }

    #[test]
    fn encodes_logged_events_request() {
        assert_eq!(
            build_logged_events_request(10),
            [1, 0, 0, 0, 200, 0, 0, 0, 4, 0, 0, 0, 10, 0, 0, 0]
        );
        assert_eq!(logged_events_len(10), 10272);
        assert_eq!(logged_events_len(u32::MAX), u32::MAX);
    }

    #[test]
    fn encodes_send_request() {
        let request = build_send_request(&event());
        assert_eq!(request[..8], [1, 0, 0, 0, 0x20, 3, 0, 0]);
        assert_eq!(request[12..], event().to_bytes());
    }

    #[test]
    fn encodes_text_request() {
        let request = build_text_request(&event(), 1033);

        assert_eq!(request[..12], [1, 0, 0, 0, 100, 0, 0, 0, 61, 0, 0, 0]);
        assert_eq!(request[12..20], [0, 0, 0, 0, 9, 4, 0, 0]);
        assert_eq!(request[20..36], [7; 16]);
        let numbers: Vec<u32> = (36..64)
            .step_by(4)
            .map(|i| u32_at(&request, i).unwrap())
            .collect();
        assert_eq!(numbers, [2, 0, 2, 52, 4, 56, 5]);
        assert_eq!(request[64..], [4, 0, 1, 0, 42, 0, 0, 0, 1]);
    }

    #[test]
    fn parses_active_alarms() {
        let bytes = event().to_bytes();
        let mut data = vec![0xAA; 4];
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        data.extend_from_slice(&bytes);
        data.extend_from_slice(&[0xAA; 4]);

        assert_eq!(parse_active_alarms(&data).unwrap(), [event()]);
        assert!(parse_active_alarms(&data[..60]).is_err());

        let none = [0xAA, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80];
        assert!(parse_active_alarms(&none).unwrap().is_empty());
    }

    #[test]
    fn parses_logged_events() {
        let bytes = event().to_bytes().repeat(2);
        let mut data = Vec::new();
        for value in [
            1,
            0xAA00C9,
            16 + bytes.len() as u32,
            0,
            2,
            16,
            bytes.len() as u32,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&bytes);

        assert_eq!(parse_logged_events(&data).unwrap(), [event(), event()]);
        assert!(parse_logged_events(&data[..40]).is_err());
        assert!(parse_text(&data).is_err());
    }

    #[test]
    fn parses_text() {
        let mut data = Vec::new();
        for value in [1u32, 101, 21, 0, 0, 16, 5] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(b"Text\0left over");
        assert_eq!(parse_text(&data).unwrap(), "Text");
    }
}
