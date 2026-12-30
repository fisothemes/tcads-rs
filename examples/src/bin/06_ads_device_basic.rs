//! Example 6: Reading the Name and State of the PLC
//! Run with: `cargo run --bin 06_ads_device_basic`
//!
//! This example uses `AdsDevice`, which creates and parses the frames for you. It asks the PLC for its
//! name, version and state. It only reads.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.

use std::time::Duration;
use tcads::client::devices::blocking::AdsDevice;
use tcads::core::AmsAddr;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    println!("Connecting to the local router...");

    // 1. Connect to the local AMS router (`127.0.0.1:48898`).
    // This automatically handles the PortConnect handshake and
    // spawns background threads to manage incoming and outgoing network traffic.
    let device = AdsDevice::connect(Duration::from_secs(5))?;

    // 2. Ask the router for its Local Net ID
    let local_net_id = device.get_local_net_id()?;
    println!("Local Net ID: {}", local_net_id);

    // 3. Define our target (The standard TwinCAT PLC runtime on Port 851)
    let plc_target = AmsAddr::new(local_net_id, 851);

    // 4. Read Device Info
    // No `AdsReadDeviceInfoRequest` or `.into_frame()` needed here.
    let (version, name) = device.read_device_info(plc_target)?;
    println!("--------------------------------");
    println!("Target PLC Name: {}", name);
    println!("Target PLC Version: {}", version);

    // 5. Read the PLC's execution state (e.g., Run, Stop, Config)
    let (ads_state, device_state) = device.read_state(plc_target)?;
    println!("Current PLC State: {:?}", ads_state);
    println!("Internal Device State: {}", device_state);

    Ok(())
}
