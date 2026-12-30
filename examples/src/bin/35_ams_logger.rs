//! Example 35: Capturing ADS Traffic
//! Run with: `cargo run --bin 35_ams_logger -- [CONFIG_PATH]`
//!
//! This example controls the AMS logger (Port 10502). It prints the logger's settings, and if it is
//! given the path of a configuration file, captures ADS traffic for two seconds.
//!
//! ## PREREQUISITE
//!
//! The TwinCAT 3 ADS Monitor (TF6010) must be installed and `TcAmsLog.exe` must be running. Without
//! it, connecting fails with "Target port not found".
//!
//! To write a configuration file, copy the `TcAmsLogger.xml` next to `TcAmsLog.exe` and change
//! `AutoSaveName`. An existing capture with that name is overwritten.

use std::thread::sleep;
use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsAmsLogger;
use tcads::core::AmsLoggerMode;

fn main() -> Result<()> {
    let logger = AdsAmsLogger::connect_local(Duration::from_secs(5))?;

    println!("Mode:          {:?}", logger.get_mode()?);
    println!("Auto save:     {}", logger.is_auto_save()?);
    println!("Auto save as:  {}", logger.get_auto_save_file()?);
    println!("File size:     {} bytes", logger.get_file_size()?);
    println!("Buffer size:   {} bytes", logger.get_buffer_size()?);

    let Some(config_path) = std::env::args().nth(1) else {
        return Ok(());
    };

    logger.start_with_config(config_path)?;

    // The logger accepts the command even if it can't start.
    if logger.get_mode()? != AmsLoggerMode::Run {
        println!("The logger did not start.");
        return Ok(());
    }

    println!("Capturing to {}...", logger.get_capture_file()?);
    sleep(Duration::from_secs(2));
    logger.stop()?;
    println!("Done.");

    Ok(())
}
