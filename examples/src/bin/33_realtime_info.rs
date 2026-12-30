//! Example 33: Real-Time Core Information
//! Run with: `cargo run --bin 33_realtime_info`
//!
//! This example reads the CPU settings, load and latency of the TwinCAT real-time core (Port 200)
//! with `AdsRealtime`. Example 5 reads the CPU settings by hand.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsRealtime;

fn main() -> Result<()> {
    let realtime = AdsRealtime::connect_local(Duration::from_secs(5))?;

    let cpu = realtime.get_cpu_settings()?;
    println!("Windows cores:   {}", cpu.windows_cpus());
    println!("Isolated cores:  {}", cpu.isolated_cpus());
    println!(
        "Real-time cores: {} (mask {:#b})",
        cpu.realtime_cpus(),
        cpu.affinity_mask()
    );
    println!("Frequency:       {} MHz", cpu.cpu_frequency());

    println!("Real-time load:  {} %", realtime.get_load()?);

    let latency = realtime.get_latency()?;
    println!("Current latency: {}", latency.current());
    println!("Highest latency: {}", latency.maximum());

    Ok(())
}
