//! Example 50: Counter Server with Routes
//! Run with: `cargo run --bin 50_server_routing`
//!
//! This is the counter of example 46, but with an async function for each address instead of one big `match`. It
//! runs until you stop it with Ctrl+C.
//!
//! | To                    | Send              | Index group | Index offset | Data           |
//! |-----------------------|-------------------|-------------|--------------|----------------|
//! | read the count        | Read              | `1`         | any          | `i32` (`DINT`) |
//! | get every new count   | Add Notification  | `1`         | any          | `i32` (`DINT`) |
//! | increase it by one    | Write             | `2`         | any          | none           |
//! | decrease it by one    | Write             | `3`         | any          | none           |
//!
//! The server prints its address, and its port is `26777`. Stop example 46 first, because it uses the same port.
//!
//! The PLC program `P_CounterClient` in `twincat/TcAdsExamples.sln` can use it too, see example 46.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use std::time::Duration;
use tcads::core::{AdsDeviceVersion, IndexGroup};
use tcads::server::Result;
use tcads::server::devices::tokio::AdsDevice;
use tcads::server::routing::{AdsDeviceRouter, Data, State, Variable, poll, read, serve, write};

const PORT: u16 = 26777;

// A server chooses its own index groups.
const COUNT_IG: IndexGroup = IndexGroup::new(1);
const INCREMENT_IG: IndexGroup = IndexGroup::new(2);
const DECREMENT_IG: IndexGroup = IndexGroup::new(3);

#[tokio::main]
async fn main() -> Result<()> {
    let router = AdsDeviceRouter::new()
        .device_info("Counter", AdsDeviceVersion::new(1, 0, 0))
        .route(COUNT_IG, read(count).subscribe(poll(count)))
        .route(INCREMENT_IG, write(increment))
        .route(DECREMENT_IG, write(decrement))
        .with_state(Variable::new(0));

    let device = AdsDevice::bind(PORT, Duration::from_secs(5)).await?;
    println!("Serving at {}", device.source());
    serve(device, router).await
}

async fn count(State(count): State<Variable<i32>>) -> Data<i32> {
    Data(count.get())
}

async fn increment(State(count): State<Variable<i32>>) {
    add(&count, 1);
}

async fn decrement(State(count): State<Variable<i32>>) {
    add(&count, -1);
}

fn add(count: &Variable<i32>, step: i32) {
    // `update` locks the value, so no step is lost if several clients write at the same time.
    let new = count.update(|count| {
        *count = count.wrapping_add(step);
        *count
    });
    println!("Count: {new}");
}
