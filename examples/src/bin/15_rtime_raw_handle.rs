//! Example 15: Reading and Writing with a Handle
//! Run with: `cargo run --bin 15_rtime_raw_handle`
//!
//! This example asks the PLC for a handle to `MAIN.nCount`. It uses the handle to read the bytes of the
//! variable and to write them back, increased by one.
//!
//! Release each handle that you no longer need, because the PLC keeps it in memory. `read_value` and
//! `write_value` manage the handles for you, see example 19.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.

use std::time::Duration;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::core::AmsAddr;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    println!("Connecting to the PLC runtime...");
    // 1. Connect to the local PLC runtime (Port 851)
    let device = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5))?;

    // 2. Ask the server for a symbol handle.
    let symbol_name = "MAIN.nCount";
    let handle = device.get_handle_by_name(symbol_name)?;
    println!("Acquired handle {handle:?} for '{symbol_name}'");

    // 3. Read the raw bytes using the handle
    // (We must know that MAIN.nCounter is a 4-byte UDINT/DINT)
    let buf = device.read_bytes_by_handle(handle, 4)?;

    // 4. Manually parse the little-endian bytes
    let mut value = u32::from_le_bytes(buf.try_into().unwrap());
    println!("Current value: {}", value);

    // 5. Mutate and pack the bytes back to Little Endian
    value += 1;
    device.write_bytes_by_handle(handle, value.to_le_bytes())?;
    println!("Wrote new value: {}", value);

    // 6. ALWAYS release handles when done to prevent PLC memory leaks!
    device.release_handle(handle)?;
    println!("Handle released safely.");

    Ok(())
}
