//! Example 39: Reading the Windows Registry
//! Run with: `cargo run --bin 39_system_service_registry -- [KEY]`
//!
//! This example uses the System Service (Port 10000) to list the subkeys and values of a key below
//! `HKEY_LOCAL_MACHINE`, by default the one with the TwinCAT system settings. It only reads.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on a Windows target, in either Config or Run mode.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;
use tcads::core::{WinRegistryHive, WinRegistryValueType};

fn main() -> Result<()> {
    let key = std::env::args().nth(1);
    let key = key
        .as_deref()
        .unwrap_or(r"SOFTWARE\Beckhoff\TwinCAT3\System");

    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;
    let hive = WinRegistryHive::LocalMachine;

    println!("{key}");

    for subkey in system.get_registry_keys(hive, key)? {
        println!("  [{subkey}]");
    }

    for value in system.get_registry_values(hive, key)? {
        let data = match (value.value_type(), value.data()) {
            (WinRegistryValueType::DWord, &[a, b, c, d]) => {
                u32::from_le_bytes([a, b, c, d]).to_string()
            }
            (WinRegistryValueType::String | WinRegistryValueType::ExpandString, text) => {
                String::from_utf8_lossy(text)
                    .trim_end_matches('\0')
                    .to_string()
            }
            (_, bytes) => format!("{bytes:02X?}"),
        };
        println!("  {} = {data}", value.name());
    }

    Ok(())
}
