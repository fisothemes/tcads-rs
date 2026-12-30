//! Example 38: Listing a Directory
//! Run with: `cargo run --bin 38_system_service_find_files`
//!
//! This example uses the System Service (Port 10000) to list the TwinCAT boot directory of the
//! target, with the size and CRC-32 of every file. It only reads.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target, in either Config or Run mode.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;
use tcads::core::AdsFilePathType;

fn main() -> Result<()> {
    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;

    // Paths are relative to the boot directory, wherever that is on the target.
    let base = AdsFilePathType::BootPath;

    for entry in system.find_files("*", base)? {
        if entry.is_directory() {
            println!("{:>10}  {:8}  {}", "<dir>", "", entry.name());
            continue;
        }

        let crc = match system.get_file_crc32(entry.name(), base) {
            Ok(crc) => format!("{crc:08X}"),
            // For example because another program has the file open.
            Err(_) => "-".to_string(),
        };
        println!("{:>10}  {crc:8}  {}", entry.size(), entry.name());
    }

    Ok(())
}
