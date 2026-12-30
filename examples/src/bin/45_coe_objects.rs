//! Example 45: CoE Object Dictionary
//! Run with: `cargo run --bin 45_coe_objects -- <NET_ID> <ADDRESS>`
//!
//! This example lists the parameters of an EtherCAT device with `AdsCoe`: every object with its
//! entries and their values. It only reads. Large object dictionaries can take a while.
//!
//! `NET_ID` is the Net ID of the EtherCAT master and `ADDRESS` the EtherCAT address of the slave.
//! Example 36 prints both. The EAP device of TwinCAT has an object dictionary as well, with the
//! address `65535`.
//!
//! `AdsCoe` was only tested with the EAP device, not with an EtherCAT slave.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be in Run mode, and the slave at least in PREOP.

use std::time::Duration;
use tcads::client::devices::blocking::AdsCoe;
use tcads::core::{AdsCoeObjectKind, AdsCoeObjectList, AmsNetId};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The largest value to print. Longer ones are reported as an error by the device.
const MAX_LEN: u32 = 256;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(net_id), Some(address)) = (args.next(), args.next()) else {
        return Err("usage: 45_coe_objects <NET_ID> <ADDRESS>".into());
    };

    let coe = AdsCoe::connect(
        net_id.parse::<AmsNetId>()?,
        address.parse()?,
        Duration::from_secs(5),
    )?;

    for index in coe.get_objects(AdsCoeObjectList::All)? {
        let object = coe.get_object_info(index)?;
        println!("{index:#06X} {} ({:?})", object.name(), object.kind());

        // Subindex 0 of an array or a record tells how many entries there are.
        let last = match object.kind() {
            AdsCoeObjectKind::Variable => 0,
            _ => coe.read_entry(index, 0, 1)?.first().copied().unwrap_or(0),
        };

        for subindex in 0..=last {
            // There can be gaps between the entries.
            let Ok(entry) = coe.get_entry_info(index, subindex) else {
                continue;
            };

            print!("  :{subindex:02X} {:<32}", entry.name().unwrap_or("?"));
            match coe.read_entry(index, subindex, MAX_LEN) {
                Ok(value) => println!(" {}", format_value(&value)),
                Err(error) => println!(" {error}"),
            }
        }
    }

    Ok(())
}

/// Formats up to 8 bytes as a number, and longer values as text if they look like it.
fn format_value(value: &[u8]) -> String {
    if value.len() <= 8 {
        let mut bytes = [0; 8];
        bytes[..value.len()].copy_from_slice(value);
        return format!("{:#X}", u64::from_le_bytes(bytes));
    }

    let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
    match std::str::from_utf8(&value[..end]) {
        Ok(text) if value[end..].iter().all(|&b| b == 0) => format!("{text:?}"),
        _ => format!("{value:02X?}"),
    }
}
