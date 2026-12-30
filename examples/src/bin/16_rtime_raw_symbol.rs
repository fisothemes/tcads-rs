//! Example 16: Reading and Writing by Address
//! Run with: `cargo run --bin 16_rtime_raw_symbol`
//!
//! This example asks the PLC for the address of `MAIN.nCount` in memory. It uses the address to read the
//! bytes of the variable and to write them back, increased by one. It uses Tokio.
//!
//! No handle has to be released, but an online change can move the variable. Then the address is wrong, so
//! ask for it again.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.

use std::time::Duration;
use tcads::client::devices::tokio::AdsRuntime;
use tcads::core::AmsAddr;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> Result<()> {
    println!("Connecting to the PLC runtime...");
    let device = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5)).await?;

    // 2. Ask the server for a symbol's information.
    let symbol_name = "MAIN.nCount";
    let sym_info = device.get_symbol_info(symbol_name).await?;

    println!(
        "Found '{}' at Index Group: {}, Index Offset: {}",
        symbol_name,
        sym_info.index_group(),
        sym_info.index_offset()
    );

    // 2. Read raw bytes using symbol information.
    let buf = device.read_bytes_by_info(&sym_info).await?;

    // 3. Manually parse the little-endian bytes
    let mut value = u32::from_le_bytes(buf.try_into().unwrap());
    println!("Current value: {}", value);

    // 4. Mutate and pack the bytes back to Little Endian
    value += 1;
    device
        .write_bytes_by_info(&sym_info, value.to_le_bytes())
        .await?;
    println!("Wrote new value: {}", value);

    Ok(())
}
