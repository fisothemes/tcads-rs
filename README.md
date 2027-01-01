[![Crates.io](https://img.shields.io/crates/v/tcads.svg)](https://crates.io/crates/tcads)
[![Documentation](https://docs.rs/tcads/badge.svg)](https://docs.rs/tcads)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

# TwinCAT ADS - Rust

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

## Example

```rust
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

The [`tcads` README](packages/tcads) has more, such as a server, extensions, and the feature flags for
Tokio.

## Connecting

Every AMS frame goes through an AMS router, which comes with TwinCAT. How you connect depends on where
your program runs:

| Your program runs on       | Connect with                                  |
|----------------------------|-----------------------------------------------|
| A computer with TwinCAT    | `connect` or `connect_local`                  |
| A computer without TwinCAT | `connect_remote`, to the router of the target |

```rust
use std::time::Duration;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::core::AmsAddr;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source: AmsAddr = "192.168.1.10.1.1:32769".parse()?;
    let target: AmsAddr = "192.168.1.120.1.1:851".parse()?;

    let plc = AdsRuntime::connect_remote(
        "192.168.1.120:48898",
        source,
        target,
        Duration::from_secs(5),
    )?;

    let count: u32 = plc.read_value("MAIN.nCount")?;
    println!("nCount is {count}");

    Ok(())
}
```

The target only accepts AMS frames from addresses it knows. Add `source` to it as a static route first,
see [Connecting without a local router](docs/static-routes.md).

On Beckhoff RT Linux and TwinCAT/BSD, the router uses a Unix domain socket instead of TCP. `connect`
finds it by itself, see [Connecting over Unix domain sockets](docs/unix-domain-sockets.md).

## Creating PLC types

You can describe PLC types and variables with Rust types, for example to test without a PLC or to write a server
with its own variables. This needs the feature `derive`, see
[Creating PLC types and variables](docs/creating-types.md).

## Examples

The examples are in [`examples/src/bin`](examples/src/bin). Start one with its file name, such as
`cargo run --bin 19_rtime_value_methods`. Those that need a PLC use the TwinCAT project in
[`examples/twincat`](examples/twincat).

## Crates

| Crate                                   | Contains                                           |
|-----------------------------------------|----------------------------------------------------|
| [`tcads`](packages/tcads)               | All crates below in one                            |
| [`tcads-client`](packages/tcads-client) | `AdsDevice` clients                                |
| [`tcads-server`](packages/tcads-server) | `AdsDevice` servers                                |
| [`tcads-core`](packages/tcads-core)     | Structures and definitions of the ADS protocol     |
| [`tcads-io`](packages/tcads-io)         | Transport layer that sends and receives AMS frames |
| [`tcads-serde`](packages/tcads-serde)   | Conversion between Rust types and PLC memory       |
| [`tcads-derive`](packages/tcads-derive) | Procedural macros, such as `AdsType`               |

## Acknowledgments

This project builds on the work of others:

- [Beckhoff/ADS](https://github.com/Beckhoff/ADS), the official C++ library, was the main reference for
  the protocol.
- [jisotalo/ads-client](https://github.com/jisotalo/ads-client) for Node.js. Jussi Isotalo's article
  [Subscribing to TwinCAT logger in Node.js](https://jisotalo.fi/subscribing-to-twincat-logger-in-nodejs/)
  made `AdsLogger` possible.
- [birkenfeld/ads-rs](https://github.com/birkenfeld/ads-rs) and
  [JarmoCluyse/ads-go](https://github.com/JarmoCluyse/ads-go) showed how others modelled ADS in Rust and
  Go.
- [Beckhoff Information System](https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html), the
  documentation of TwinCAT and ADS.

## Disclaimer

This is an independent project, not affiliated with or endorsed by Beckhoff Automation GmbH & Co. KG.
"TwinCAT" and "ADS" are trademarks of Beckhoff Automation.
