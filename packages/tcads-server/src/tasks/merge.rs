//! Merges notifications that wait to be sent, so the router gets fewer messages.

use std::collections::HashMap;
use tcads_core::{AdsCommand, AdsHeader, AmsAddr, AmsCommand, AmsFrame};

/// The most frames the writer takes from its queue at once.
pub(crate) const MAX_WAITING_FRAMES: usize = 10_000;

/// A frame does not grow past this size (1 MiB) by merging.
const MAX_MERGED_LEN: usize = 1024 * 1024;

// Where the parts of a notification are in its frame's payload.

/// The length field of the ADS header, which counts everything after that header.
const ADS_LENGTH: usize = 20;
/// The length of everything after this field.
const STAMPS_LENGTH: usize = AdsHeader::LENGTH;
/// The number of stamps.
const STAMP_COUNT: usize = STAMPS_LENGTH + 4;
/// The stamps, each with its samples.
const STAMPS: usize = STAMP_COUNT + 4;

/// Merges the notification frames that go to the same client.
///
/// TwinCAT's router drops messages without an error when too many arrive together. What counts is
/// the number of messages, not their size.
///
/// The samples of a client stay in order, and keep their timestamps. Every other frame, such as an
/// answer, stays between the samples that were sent before and after it.
pub(crate) fn merge(frames: impl IntoIterator<Item = AmsFrame>) -> Vec<AmsFrame> {
    let mut merged: Vec<AmsFrame> = Vec::new();
    // Where the notification frame is that can still grow, for each client and source.
    let mut open: HashMap<(AmsAddr, AmsAddr), usize> = HashMap::new();

    for frame in frames {
        let Some(header) = ads_header(&frame) else {
            open.clear();
            merged.push(frame);
            continue;
        };

        let route = (*header.target(), *header.source());
        let is_notification = header.command_id() == AdsCommand::AdsDeviceNotification
            && frame.payload().len() >= STAMPS;
        if !is_notification {
            open.remove(&route);
            merged.push(frame);
            continue;
        }

        if let Some(&index) = open.get(&route)
            && merged[index].payload().len() + frame.payload().len() <= MAX_MERGED_LEN
        {
            append(&mut merged[index], &frame);
        } else {
            open.insert(route, merged.len());
            merged.push(frame);
        }
    }
    merged
}

fn ads_header(frame: &AmsFrame) -> Option<AdsHeader> {
    if frame.header().command() != AmsCommand::AdsCommand {
        return None;
    }
    let (header, _) = AdsHeader::parse_prefix(frame.payload()).ok()?;
    Some(header)
}

/// Adds the stamps of `other` to `frame`. Both must be notification frames.
fn append(frame: &mut AmsFrame, other: &AmsFrame) {
    let empty = AmsFrame::empty(AmsCommand::AdsCommand);
    let (_, mut payload) = std::mem::replace(frame, empty).into_parts();

    let stamps = read_u32(&payload, STAMP_COUNT) + read_u32(other.payload(), STAMP_COUNT);
    payload.extend_from_slice(&other.payload()[STAMPS..]);

    let len = payload.len();
    write_u32(&mut payload, ADS_LENGTH, len - AdsHeader::LENGTH);
    write_u32(&mut payload, STAMPS_LENGTH, len - STAMP_COUNT);
    write_u32(&mut payload, STAMP_COUNT, stamps as usize);
    *frame = AmsFrame::new(AmsCommand::AdsCommand, payload);
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn write_u32(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}
