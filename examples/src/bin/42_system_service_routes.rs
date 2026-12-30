//! Example 42: Adding and Removing a Route
//! Run with: `cargo run --bin 42_system_service_routes`
//!
//! This example uses the System Service (Port 10000) to add a route to the target, list it, and
//! remove it again. The route is temporary and leads to `192.0.2.1`, an address no real device has.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on the target, in either Config or Run mode.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;
use tcads::core::{AdsRouteFlags, AmsNetId};

const NAME: &str = "tcads-example";

fn main() -> Result<()> {
    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;

    // Without NO_OVERRIDE, an existing route with this name would be replaced.
    system.add_route(
        NAME,
        AmsNetId::new(192, 0, 2, 1, 1, 1),
        "192.0.2.1",
        AdsRouteFlags::TEMPORARY | AdsRouteFlags::NO_OVERRIDE,
    )?;
    println!("Added the route {NAME}.");

    for route in system.get_routes()? {
        println!(
            "{:<20} {:<24} {}",
            route.name(),
            route.net_id().to_string(),
            route.address()
        );
    }

    system.remove_route(NAME)?;
    println!("Removed the route {NAME}.");

    Ok(())
}
