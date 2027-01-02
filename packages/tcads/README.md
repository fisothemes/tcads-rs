[![Crates.io](https://img.shields.io/crates/v/tcads.svg)](https://crates.io/crates/tcads)
[![Documentation](https://docs.rs/tcads/badge.svg)](https://docs.rs/tcads)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS

`tcads` is a native Rust implementation of Beckhoff's TwinCAT ADS protocol.

The aim is to cover the complete protocol, so that you can run, test and replace services such as
TF6310 (TCP/IP) without a TwinCAT installation.

Currently, you can create `AdsDevice` clients and servers that connect to a TwinCAT router. These
clients build on `AdsDevice`:

| Client                                 | Access to                                           |
|----------------------------------------|-----------------------------------------------------|
| `AdsRuntime`                           | PLC variables, notifications and method calls (RPC) |
| `AdsSystemService`                     | Files, processes, routes and registry of the target |
| `AdsLogger`, `AdsEventLogger`          | TwinCAT log, messages and alarms                    |
| `AdsTask`, `AdsRealtime`               | CPU load, cycle times and latency                   |
| `AdsIo`, `AdsEtherCatMaster`, `AdsCoe` | I/O devices, EtherCAT states and parameters         |
| `AdsRouter`, `AdsAmsLogger`            | Registered ports, router memory, traffic captures   |
| `AdsLicense`                           | Installed licenses and system ID                    |

For any other ADS port, use `AdsDevice` directly.

## Installation

```toml
[dependencies]
tcads = "0.3.0-alpha.1"
```

The API can change until version 1.0.

## Examples

### Read and write PLC variables

```rust,no_run
use std::time::Duration;
use tcads::client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let count: u32 = plc.read_value("MAIN.nCount")?;
    plc.write_value("MAIN.nCount", count + 1)?;

    Ok(())
}
```

`851` is the port of the first PLC runtime. The Rust type must match the PLC type, so a `UDINT` is
read as a `u32`. A call fails if the PLC does not answer within the timeout of 5 seconds.

### Use several clients on one connection

```rust,no_run
use std::time::Duration;
use tcads::client::devices::blocking::{AdsDevice, AdsRealtime, AdsSystemService};
use tcads::core::AmsNetId;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let device = AdsDevice::connect(Duration::from_secs(5))?;

    let system = AdsSystemService::new(device.clone(), AmsNetId::local());
    let realtime = AdsRealtime::new(device.clone(), AmsNetId::local());

    println!("Host name: {}", system.get_host_name()?);
    println!("TwinCAT version: {}", system.get_product_version()?);
    println!("Real-time load: {} %", realtime.get_load()?);

    Ok(())
}
```

A clone of an `AdsDevice` uses the same connection. `AmsNetId::local()` addresses the computer the
program runs on. For another target, use its AMS Net ID, such as `"192.168.1.120.1.1".parse()?`.

### Extensions

If a client lacks a feature, add it with `AdsDeviceExt`. This trait gives every client the ADS commands
for its target, such as `read`, `write` and `read_state`. Here, `AdsRealtime` gets a method that reads
the CPU limit of the real-time core:

```rust,no_run
use std::error::Error;
use std::time::Duration;
use tcads::client::devices::blocking::{AdsDeviceExt, AdsRealtime};
use tcads::core::{IndexGroup, IndexOffset};

trait LoadLimit {
    fn get_load_limit(&self) -> Result<u32, Box<dyn Error>>;
}

impl LoadLimit for AdsRealtime {
    fn get_load_limit(&self) -> Result<u32, Box<dyn Error>> {
        let data = self.read(IndexGroup::new(1), IndexOffset::new(7), 4)?;
        Ok(u32::from_le_bytes(data.as_slice().try_into()?))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let realtime = AdsRealtime::connect_local(Duration::from_secs(5))?;

    println!("Load: {} %", realtime.get_load()?);
    println!("Limit: {} %", realtime.get_load_limit()?);

    Ok(())
}
```

### Write a server

```rust,no_run
use std::time::Duration;
use tcads::core::AdsState;
use tcads::server::devices::blocking::AdsDevice;
use tcads::server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    let mut count: u32 = 0;

    for request in server.incoming() {
        match request {
            AdsRequest::ReadState(responder) => responder.ok(AdsState::Run, 0)?,
            AdsRequest::Read { responder, .. } => {
                count += 1;
                responder.ok(count.to_le_bytes())?
            }
            _ => {}
        }
    }

    Ok(())
}
```

This server counts how often it is read. A PLC can read it with `ADSREAD` on port `26777`, and a Rust
program with `AdsDevice::read`. Requests without an answer, here all others, get the error
`AdsErrDeviceSrvNotSupp`.

For a server with many addresses, turn on the feature `routing` and write an async function for each of them. The
[`tcads-server` README][server] shows you how to do it.

### Create ADS requests

`tcads::core` has the structures of the ADS protocol. This program creates a request and converts it to
bytes, without a connection:

```rust
use tcads::core::protocol::AdsReadRequest;
use tcads::core::{AmsAddr, IndexGroup, IndexOffset};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let target: AmsAddr = "192.168.1.120.1.1:851".parse()?;
    let source: AmsAddr = "192.168.1.10.1.1:32750".parse()?;

    let request = AdsReadRequest::new(
        target,
        source,
        1, // Invoke ID, to match the response to this request
        IndexGroup::PLC_MEMORY_BYTES,
        IndexOffset::ZERO,
        4, // Bytes to read
    );
    let bytes = request.into_frame().to_vec();

    println!("{} bytes", bytes.len()); // 50 bytes

    Ok(())
}
```

### Send AMS frames

`tcads::io` sends and receives AMS frames, which carry the ADS requests and responses. This program asks
the router for an address:

```rust,no_run
use tcads::core::protocol::{PortConnectRequest, PortConnectResponse};
use tcads::io::blocking::TcpAmsStream;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = TcpAmsStream::connect("127.0.0.1:48898")?;

    stream.write_frame(&PortConnectRequest::default().into_frame())?;
    let response = PortConnectResponse::try_from(&stream.read_frame()?)?;

    println!("The router assigned {}", response.addr());

    Ok(())
}
```

## Features

| Feature    | Default | Adds                                                                           |
|------------|---------|--------------------------------------------------------------------------------|
| `blocking` | yes     | Clients and servers that use threads                                           |
| `tokio`    | no      | Async clients and servers                                                      |
| `routing`  | no      | `tcads::server::routing`, an async function for each address. Includes `tokio` |
| `derive`   | no      | `tcads::derive`, macros such as `AdsType`                                      |

## Further reading

- [More examples][examples], from AMS frames to a web server, with a TwinCAT project to run them
  against
- Guides: [connect without a local router][routes], [connect over Unix domain sockets][uds] on
  Beckhoff RT Linux and TwinCAT/BSD, [route requests to functions][routing], and
  [create PLC types and variables][types]
- The crates that `tcads` consists of: [`tcads-client`][client], [`tcads-server`][server],
  [`tcads-core`][core], [`tcads-io`][io], [`tcads-serde`][serde] and [`tcads-derive`][derive]
- Beckhoff's [introduction to ADS][ads]

[examples]: https://github.com/fisothemes/tcads-rs/tree/master/examples
[routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
[uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
[client]: https://docs.rs/tcads-client
[server]: https://docs.rs/tcads-server
[core]: https://docs.rs/tcads-core
[io]: https://docs.rs/tcads-io
[serde]: https://docs.rs/tcads-serde
[derive]: https://docs.rs/tcads-derive
[routing]: https://github.com/fisothemes/tcads-rs/blob/master/docs/routing-requests.md
[types]: https://github.com/fisothemes/tcads-rs/blob/master/docs/creating-types.md
[ads]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html
