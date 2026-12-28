# TwinCAT ADS Server

A framework for building custom ADS servers and devices in Rust.

An ADS server registers a port on an AMS router and answers the ADS requests that clients send
to that port. Any ADS client, including TwinCAT itself, can then talk to it like any other
device.

> **Work in progress.** The blocking server handles every plain ADS command (device info, state,
> read, write, read/write, write control), sum commands and notifications. The Tokio server
> is not written yet, and the API may still change.

```rust,no_run
use std::time::Duration;
use tcads_core::{AdsDeviceVersion, AdsState};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::blocking::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;

    for request in server.incoming() {
        match request {
            AdsRequest::ReadDeviceInfo(resp) => {
                resp.ok(AdsDeviceVersion::new(0, 2, 2), "Rust Server")?
            }
            AdsRequest::ReadState(resp) => resp.ok(AdsState::Run, 0)?,
            // Dropped responders answer with AdsErrDeviceAborted
            _ => {}
        }
    }

    server.join()?;
    Ok(())
}
```

Most users get this crate through [`tcads`][tcads] as `tcads::server`.

[tcads]: https://github.com/fisothemes/tcads-rs/tree/master/packages/tcads
