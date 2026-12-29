//! Example 28: Extensions with `AdsDeviceExt`
//! Run with: `cargo run --bin 28_ads_device_ext`
//!
//! Every client implements `AdsDeviceExt`. This trait has the ADS commands for the target of the
//! client, such as `read`, `write` and `read_state`. Use it to add a feature that a client lacks.
//!
//! This example adds a method to `AdsRealtime` that reads the CPU limit of the real-time core. The
//! index group and offset are not documented by Beckhoff.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be in Run mode on the target.

use std::error::Error;
use std::time::Duration;
use tcads::client::devices::blocking::{AdsDeviceExt, AdsRealtime};
use tcads::core::{IndexGroup, IndexOffset};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The feature that `AdsRealtime` lacks. As a trait, it can be called like any other method.
trait LoadLimit {
    /// Reads the highest load in percent that TwinCAT may put on the real-time core.
    fn get_load_limit(&self) -> Result<u32>;
}

impl LoadLimit for AdsRealtime {
    fn get_load_limit(&self) -> Result<u32> {
        // The answer is a little-endian `u32`.
        let data = self.read(IndexGroup::new(1), IndexOffset::new(7), 4)?;
        Ok(u32::from_le_bytes(data.as_slice().try_into()?))
    }
}

fn main() -> Result<()> {
    let realtime = AdsRealtime::connect_local(Duration::from_secs(5))?;

    // Commands that every client gets from the trait
    let (state, _) = realtime.read_state()?;
    println!("{}: {state:?}", realtime.target());

    println!("Load: {} %", realtime.get_load()?);
    println!("Limit: {} %", realtime.get_load_limit()?);

    Ok(())
}
