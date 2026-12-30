//! Example 32: AMS Router Information
//! Run with: `cargo run --bin 32_router_info`
//!
//! This example reads the state of the AMS router (Port 1): its memory use, the ports registered
//! on it, and the remotes it delivers to.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target, in either Config or Run mode.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsRouter;

fn main() -> Result<()> {
    let router = AdsRouter::connect_local(Duration::from_secs(5))?;

    let info = router.get_info()?;
    println!(
        "Router memory: {} of {} bytes free",
        info.available_memory(),
        info.max_memory()
    );

    println!("\n{:<6} {:<20} {:<32} Flags", "Port", "Type", "Name");
    for port in router.get_ports()? {
        println!(
            "{:<6} {:<20} {:<32} {}",
            port.port().as_u16(),
            format!("{:?}", port.port_type()),
            port.name(),
            port.flags()
        );
    }

    println!("\nRemotes:");
    for remote in router.get_remotes()? {
        println!("{:<24} {}", remote.net_id().to_string(), remote.name());
    }

    Ok(())
}
