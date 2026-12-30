//! Example 36: I/O Devices and EtherCAT States
//! Run with: `cargo run --bin 36_io_devices`
//!
//! This example lists the devices of the I/O configuration (Port 300), and the state of every slave
//! of the EtherCAT masters among them (Port 65535). It only reads.
//!
//! `AdsIo` and `AdsEtherCatMaster` were only tested in simulation, without real I/O hardware.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be in Run mode with an I/O device in the active configuration. Simulated I/O works
//! too, but then every slave is reported as not present.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::{AdsDeviceExt, AdsEtherCatMaster, AdsIo};

fn main() -> Result<()> {
    let io = AdsIo::connect_local(Duration::from_secs(5))?;

    for device in io.get_devices()? {
        println!(
            "Device {}: {} (type {}, Net ID {})",
            device.id(),
            device.name(),
            device.device_type(),
            device.net_id()
        );

        // Share the connection. Only EtherCAT masters answer.
        let master = AdsEtherCatMaster::new(io.device().clone(), device.net_id());
        let Ok(state) = master.get_state() else {
            println!("  Not an EtherCAT master.");
            continue;
        };
        println!("  Master state: {state:?}");

        let addresses = master.get_slave_addresses()?;
        let states = master.get_slave_states()?;
        for (address, slave) in addresses.into_iter().zip(states) {
            let identity = master.get_slave_identity(address)?;
            println!(
                "  Slave {address}: {:?}, link {}, vendor {}, product code {:#010X}",
                slave.state(),
                slave.link(),
                identity.vendor_id(),
                identity.product_code()
            );
        }
    }

    Ok(())
}
