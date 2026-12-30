//! Example 41: Task Information
//! Run with: `cargo run --bin 41_task_info`
//!
//! This example finds the real-time tasks through the AMS router and prints the cycle time, the
//! average execution time and the load of each, measured over one second with `AdsTask`.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be in Run mode on the target.

use std::time::{Duration, Instant};
use tcads::client::Result;
use tcads::client::devices::blocking::{AdsDevice, AdsRouter, AdsTask};
use tcads::core::{AdsPortType, AmsAddr};

fn main() -> Result<()> {
    let device = AdsDevice::connect(Duration::from_secs(5))?;
    let net_id = device.get_local_net_id()?;
    let router = AdsRouter::new(device.clone(), net_id);

    // Ports of the right type that do not have an account, such as PLC runtimes, are left out.
    let mut tasks = Vec::new();
    for port in router.get_ports()? {
        if matches!(
            port.port_type(),
            AdsPortType::R0Task | AdsPortType::R0TaskInterface
        ) {
            let task = AdsTask::new(device.clone(), AmsAddr::new(net_id, port.port()));
            if let Ok(account) = task.get_account() {
                tasks.push((port, task, account, Instant::now()));
            }
        }
    }

    std::thread::sleep(Duration::from_secs(1));

    println!(
        "{:<6} {:<20} {:>12} {:>14} {:>8}",
        "Port", "Name", "Cycle time", "Average run", "Load"
    );
    for (port, task, before, start) in tasks {
        let used = task.get_account()?.since(&before);
        let elapsed = start.elapsed();

        println!(
            "{:<6} {:<20} {:>12} {:>14} {:>6.2} %",
            port.port().as_u16(),
            port.name(),
            format!("{:?}", task.get_cycle_times()?),
            format!("{:?}", used.cpu_time() / used.cycle_count().max(1)),
            used.cpu_time().as_secs_f64() / elapsed.as_secs_f64() * 100.0
        );
    }

    Ok(())
}
