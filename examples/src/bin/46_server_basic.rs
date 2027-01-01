//! Example 46: Counter Server
//! Run with: `cargo run --bin 46_server_basic`
//!
//! This example is an ADS device with a counter. It runs until you stop it with Ctrl+C.
//!
//! | To                    | Send              | Index group | Index offset | Data           |
//! |-----------------------|-------------------|-------------|--------------|----------------|
//! | read the count        | Read              | `1`         | any          | `i32` (`DINT`) |
//! | get every new count   | Add Notification  | `1`         | any          | `i32` (`DINT`) |
//! | increase it by one    | Write             | `2`         | any          | none           |
//! | decrease it by one    | Write             | `3`         | any          | none           |
//!
//! Use it with any ADS client you like. The server prints its address, and its port is `26777`.
//!
//! A PLC can use it too. In the program `P_CounterClient` in `twincat/TcAdsExamples.sln`, set `bEnable`
//! to `TRUE` to read the count into `nCount`. Then set `bIncrement` or `bDecrement` to `TRUE` to change
//! it.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use std::time::Duration;
use tcads::core::{AdsDeviceVersion, AdsReturnCode, AdsState, IndexGroup};
use tcads::server::Result;
use tcads::server::devices::blocking::AdsDevice;
use tcads::server::tasks::{AdsRequest, Notifier};

const PORT: u16 = 26777;

// A server chooses its own index groups.
const COUNT_IG: IndexGroup = IndexGroup::new(1);
const INCREMENT_IG: IndexGroup = IndexGroup::new(2);
const DECREMENT_IG: IndexGroup = IndexGroup::new(3);

fn main() -> Result<()> {
    let server = AdsDevice::bind(PORT, Duration::from_secs(5))?;
    println!("Serving at {}", server.source());

    let mut count: i32 = 0;
    let mut subscribers: Vec<Notifier> = Vec::new();

    for request in server.incoming() {
        match request {
            AdsRequest::ReadDeviceInfo(responder) => {
                responder.ok(AdsDeviceVersion::new(1, 0, 0), "Counter")?
            }
            AdsRequest::ReadState(responder) => responder.ok(AdsState::Run, 0)?,

            AdsRequest::Read {
                index_group: COUNT_IG,
                responder,
                ..
            } => responder.ok(count.to_le_bytes())?,

            AdsRequest::Write {
                index_group,
                responder,
                ..
            } => {
                match index_group {
                    INCREMENT_IG => count = count.wrapping_add(1),
                    DECREMENT_IG => count = count.wrapping_sub(1),
                    _ => {
                        responder.err(AdsReturnCode::AdsErrDeviceInvalidGrp)?;
                        continue;
                    }
                }
                responder.ok()?;
                println!("Count: {count}");

                // `notify` fails when a client has left, which removes it from the list.
                subscribers.retain(|subscriber| subscriber.notify(count.to_le_bytes()).is_ok());
            }

            AdsRequest::AddNotification {
                index_group: COUNT_IG,
                responder,
                ..
            } => {
                let subscriber = responder.ok()?;
                // Clients expect the current value right after they subscribe.
                if subscriber.notify(count.to_le_bytes()).is_ok() {
                    subscribers.push(subscriber);
                }
            }

            // Requests without an answer get the error `AdsErrDeviceSrvNotSupp`.
            _ => {}
        }
    }

    Ok(())
}
