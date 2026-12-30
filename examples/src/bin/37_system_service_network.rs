//! Example 37: Network Settings of the Target
//! Run with: `cargo run --bin 37_system_service_network -- [HOST_NAME]`
//!
//! This example uses the System Service (Port 10000) to list the network adapters and IPv4
//! addresses of the target. If it is given a host name, it looks up its address from the target.
//! It only reads.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target, in either Config or Run mode. Only tested on Windows.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;

fn main() -> Result<()> {
    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;

    for adapter in system.get_network_adapters()? {
        let mac: Vec<_> = adapter
            .mac_address()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();

        println!("{} (interface {})", adapter.description(), adapter.index());
        println!("  MAC address: {}", mac.join("-"));
        for (address, mask) in adapter.ip_addresses() {
            println!("  IP address:  {address} (mask {mask})");
        }
        for gateway in adapter.gateways() {
            println!("  Gateway:     {gateway}");
        }
        println!("  Uses DHCP:   {}", adapter.is_dhcp_enabled());
    }

    println!("\nAddresses in use:");
    for info in system.get_ip_addresses()? {
        println!(
            "  {} on interface {}",
            info.address(),
            info.interface_index()
        );
    }

    if let Some(name) = std::env::args().nth(1) {
        println!("\n{name} is {}", system.resolve_host_name(&name)?);
    }

    Ok(())
}
