//! Example 18: Noticing Downloads
//! Run with: `cargo run --bin 18_rtime_symbol_version`
//!
//! This example prints the symbol version of the PLC, and each new one until you stop it with Ctrl+C.
//!
//! The symbol version changes with each login with download, but not with an online change. Example 40
//! notices both.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.
//!
//! While the example runs, log in with a download to see a new version.

use std::time::Duration;
use tcads::client::AdsNotification;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::core::AmsAddr;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    println!("Connecting to the PLC runtime...");
    // 1. Connect to the local PLC runtime (Port 851)
    let device = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5))?;

    // 2. Fetch the symbol version.
    let version = device.get_symbol_version()?;
    println!("Symbol Version: {}", version);

    // 3. Subscribe to symbol version changes.
    let (recv, _notif_handle) = device.subscribe_symbol_version()?;

    for result in recv.iter() {
        let AdsNotification {
            timestamp, value, ..
        } = result?;
        println!("Symbol Version Changed at {timestamp}: {value}");
    }

    Ok(())
}
