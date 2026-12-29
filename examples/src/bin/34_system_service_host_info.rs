//! Example 34: Host Name and Routes
//! Run with: `cargo run --bin 34_system_service_host_info`
//!
//! This example uses the System Service (Port 10000) to print the name of the target and the routes
//! configured on it. It only reads.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target, in either Config or Run mode.

use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;

fn main() -> Result<()> {
    let system = AdsSystemService::connect_local(None)?;

    println!("Host name:         {}", system.get_host_name()?);
    println!("Router address:    {}", system.get_router_socket_address()?);
    println!("User-mode runtime: {}", system.is_user_mode_runtime()?);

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

    Ok(())
}
