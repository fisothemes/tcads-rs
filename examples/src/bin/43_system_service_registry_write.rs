//! Example 43: Writing to the Windows Registry
//! Run with: `cargo run --bin 43_system_service_registry_write`
//!
//! This example uses the System Service (Port 10000) to create the key `SOFTWARE\tcads-example`
//! below `HKEY_LOCAL_MACHINE`, write two values, read them back, and delete the key again. It stops
//! if the key exists already.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on a Windows target, in either Config or Run mode.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;
use tcads::core::{WinRegistryHive, WinRegistryValueType};

const HIVE: WinRegistryHive = WinRegistryHive::LocalMachine;
const KEY: &str = r"SOFTWARE\tcads-example";

fn main() -> Result<()> {
    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;

    if system
        .get_registry_keys(HIVE, "SOFTWARE")?
        .iter()
        .any(|name| name == "tcads-example")
    {
        println!("The key {KEY} exists already, so it is left alone.");
        return Ok(());
    }

    // Text needs its null terminator.
    let count = 42u32.to_le_bytes();
    system.set_registry_value(HIVE, KEY, "Count", WinRegistryValueType::DWord, count)?;
    system.set_registry_value(HIVE, KEY, "Name", WinRegistryValueType::String, b"tcads\0")?;

    for value in system.get_registry_values(HIVE, KEY)? {
        println!(
            "{} ({:?}): {:?}",
            value.name(),
            value.value_type(),
            value.data()
        );
    }

    // This deletes the key with everything in it.
    system.delete_registry_key(HIVE, KEY)?;
    println!("Deleted the key {KEY}.");

    Ok(())
}
