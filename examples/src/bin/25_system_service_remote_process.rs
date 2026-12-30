//! Example 25: Starting a Program on the Target
//! Run with: `cargo run --bin 25_system_service_remote_process`
//!
//! This example uses the System Service (Port 10000) to print the time of the target and to start `cmd.exe`.
//! The command writes the file `tcads_process_test.txt` to `C:\TwinCAT\3.1\Boot`. The file stays there.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode. The folder must exist.

use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsSystemService;

fn main() -> Result<()> {
    println!("Connecting to local System Service (Port 10000)...");
    let device = AdsSystemService::connect_local(Duration::from_secs(5))?;

    // 1. Query the target host's local system time
    let local_time = device.get_time_local()?;
    println!("Host local system time: {}", local_time);

    // 2. Start a process on the host operating system
    println!("Spawning background process on target host OS...");
    device.start_process_on_host(
        r#"C:\Windows\System32\cmd.exe"#,
        r#"C:\TwinCAT\3.1\Boot"#,
        r#"/C echo Process started by tcads-rs > tcads_process_test.txt"#,
        true, // hidden process
    )?;

    println!("Process launched successfully on host system.");

    Ok(())
}
