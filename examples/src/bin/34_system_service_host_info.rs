//! Example 34: Host Name, Time Zone, Routes, and Environment
//! Run with: `cargo run --bin 34_system_service_host_info`
//!
//! This example uses the System Service (Port 10000) to print the name, operating system and time
//! zone of the target, the routes configured on it, and the environment variables TwinCAT adds. It
//! only reads.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target, in either Config or Run mode.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;

fn main() -> Result<()> {
    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;

    println!("Host name:         {}", system.get_host_name()?);
    println!("Router address:    {}", system.get_router_socket_address()?);
    println!("User-mode runtime: {}", system.is_user_mode_runtime()?);
    println!("OS version:        {}", system.get_os_version()?);
    println!("Startup state:     {:?}", system.get_startup_state()?);

    let zone = system.get_time_zone()?;
    println!(
        "Time zone:         {}, {:+} minutes from UTC now",
        zone.standard_name(),
        zone.utc_offset_minutes()
    );

    println!("\nRoutes:");
    for route in system.get_routes()? {
        println!(
            "{:<20} {:<24} {:<20} {:?}, flags: {}",
            route.name(),
            route.net_id().to_string(),
            route.address(),
            route.transport(),
            route.flags()
        );
    }

    println!("\nTwinCAT environment variables:");
    for (name, value) in system.get_twincat_env_vars()? {
        println!("{name} = {value}");
    }

    let temp = system.expand_env_vars("%TEMP%")?;
    println!("\nTemporary files of the System Service go to {temp}");

    Ok(())
}
