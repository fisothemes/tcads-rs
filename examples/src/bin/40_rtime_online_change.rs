//! Example 40: Noticing Online Changes
//! Run with: `cargo run --bin 40_rtime_online_change`
//!
//! This example prints a message for every online change and every download of the PLC program.
//!
//! An online change does not change the symbol version (see example 18), but it can change the type
//! of a variable. This is the moment to clear the symbol cache.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.
//!
//! While the example runs, change something in the program and log in with an online change.

use std::thread::sleep;
use std::time::Duration;
use tcads::client::AdsNotification;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::client::{Error, Result};
use tcads::core::AmsAddr;

fn main() -> Result<()> {
    let plc = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5))?;

    loop {
        let changes = match plc.subscribe_online_change_count() {
            Ok((changes, _)) => changes,
            // Right after a download the PLC may not be ready yet.
            Err(Error::AdsReturnCode(_)) => {
                sleep(Duration::from_millis(500));
                continue;
            }
            Err(err) => return Err(err),
        };

        loop {
            match changes.recv() {
                Ok(AdsNotification {
                    timestamp, value, ..
                }) => {
                    println!("{timestamp}: {value} online change(s) since the last download");
                    plc.invalidate_symbol_cache();
                }
                Err(Error::HandleInvalidated(_)) => {
                    println!("The program was downloaded.");
                    break;
                }
                Err(err) => return Err(err),
            }
        }
    }
}
