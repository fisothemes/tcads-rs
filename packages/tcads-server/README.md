[![Crates.io](https://img.shields.io/crates/v/tcads-server.svg)](https://crates.io/crates/tcads-server)
[![Documentation](https://docs.rs/tcads-server/badge.svg)](https://docs.rs/tcads-server)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS Server

This crate contains an `AdsDevice` that acts as a server in the TwinCAT ADS protocol. It receives
requests from client devices, such as a PLC, an HMI or another Rust program, and your code answers them.

A server needs an AMS port that no other device on the router uses. Use `26000` to `26999` for your own
servers. The [ADS specification][specification] lists the other ports.

## Installation

```toml
[dependencies]
tcads-server = "0.2.0-alpha.2"
```

The types from [`tcads-core`](https://docs.rs/tcads-core), such as `IndexGroup`, are included as
`tcads_server::core`. This crate is also part of [`tcads`](https://docs.rs/tcads), as `tcads::server`.

| Feature    | Default | Adds                                                 |
|------------|---------|------------------------------------------------------|
| `blocking` | yes     | `devices::blocking`, a server that uses threads      |
| `tokio`    | no      | `devices::tokio`, the same server for async programs |

## Answering requests

This server has a counter that clients can read and write:

```rust,no_run
use std::time::Duration;
use tcads_server::core::{AdsReturnCode, IndexGroup};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::AdsRequest;

const COUNT: IndexGroup = IndexGroup::new(1);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    let mut count: u32 = 0;

    for request in server.incoming() {
        match request {
            AdsRequest::Read { index_group: COUNT, responder, .. } => {
                responder.ok(count.to_le_bytes())?;
            }
            AdsRequest::Write { index_group: COUNT, data, responder, .. } => {
                match data.try_into() {
                    Ok(bytes) => {
                        count = u32::from_le_bytes(bytes);
                        responder.ok()?;
                    }
                    Err(_) => responder.err(AdsReturnCode::AdsErrDeviceInvalidSize)?,
                }
            }
            _ => {} // The client gets an error
        }
    }

    Ok(())
}
```

The index group and index offset say which data the client wants. You choose their meaning for your
server.

Each request has a `responder`. Call `ok` to answer it or `err` to refuse it. If you drop the responder,
the client gets the error `AdsErrDeviceAborted`.

### Connecting

`bind` registers the server's port at an AMS router. You always need a router, either on the host or a
remote computer:

| Function      | Router              | Connection                                               |
|---------------|---------------------|----------------------------------------------------------|
| `bind`        | On your computer    | Chosen for you                                           |
| `bind_tcp`    | On your computer    | TCP, at the address you choose                           |
| `bind_uds`    | On your computer    | [Unix domain socket][uds], on RT Linux and TwinCAT/BSD   |
| `bind_remote` | On another computer | TCP                                                      |

For `bind_remote`, first [add a route][routes] for your program on the other computer.

Clients reach the server at the router's AMS Net ID and the server's port. With `bind_remote`, they use
the Net ID of the route. `source` returns the full address.

### Reporting the name and state

Clients can ask any ADS device for its name, version and state, and ask it to change its state:

```rust,no_run
use std::time::Duration;
use tcads_server::core::{AdsDeviceVersion, AdsReturnCode, AdsState};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    let mut state = AdsState::Run;

    for request in server.incoming() {
        match request {
            AdsRequest::ReadDeviceInfo(responder) => {
                responder.ok(AdsDeviceVersion::new(1, 0, 0), "Rust Server")?;
            }
            AdsRequest::ReadState(responder) => responder.ok(state, 0)?,
            AdsRequest::WriteControl { ads_state, responder, .. } => match ads_state {
                AdsState::Run | AdsState::Stop => {
                    state = ads_state;
                    responder.ok()?;
                }
                _ => responder.err(AdsReturnCode::AdsErrDeviceInvalidState)?,
            },
            _ => {}
        }
    }

    Ok(())
}
```

## Sending notifications

When a client subscribes, `ok` returns a `Notifier`. Use it to send values to that client. This server
sends its value each time a client writes it:

```rust,no_run
use std::time::Duration;
use tcads_server::devices::blocking::{AdsDevice, Notifier};
use tcads_server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    let mut value = vec![0; 4];
    let mut notifiers: Vec<Notifier> = Vec::new();

    for request in server.incoming() {
        match request {
            AdsRequest::AddNotification { responder, .. } => {
                let notifier = responder.ok()?;
                notifier.notify(&value).ok(); // Send the current value first
                notifiers.push(notifier);
            }
            AdsRequest::Write { data, responder, .. } if !data.is_empty() => {
                value = data;
                responder.ok()?;

                // Send the new value, and remove the subscriptions that have ended
                notifiers.retain(|notifier| notifier.notify(&value).is_ok());
            }
            _ => {}
        }
    }

    Ok(())
}
```

The subscription ends when the client unsubscribes or leaves, or when you drop the `Notifier`.

To send several values in one message, use a `NotificationBatch`.

### Sending at an interval

A `Notifier` can move to another thread. This server sends how long it has been running, at the cycle
time that the client asks for:

```rust,no_run
use std::thread;
use std::time::{Duration, Instant};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    let start = Instant::now();

    for request in server.incoming() {
        if let AdsRequest::AddNotification { attributes, responder, .. } = request {
            let notifier = responder.ok()?;
            let cycle_time = attributes.cycle_time().max(Duration::from_millis(1));

            thread::spawn(move || {
                while notifier.notify(start.elapsed().as_secs_f64().to_le_bytes()).is_ok() {
                    thread::sleep(cycle_time);
                }
            });
        }
    }

    Ok(())
}
```

The cycle time is at least 1 ms here, because a client can ask for `0`. The thread ends when the
subscription ends, because `notify` then returns an error.

## Answering sum commands

A sum command has several reads, writes or subscriptions in one request. Give `ok` one result for each
item. One item can fail while the others succeed:

```rust,no_run
use std::time::Duration;
use tcads_server::core::{AdsReturnCode, IndexOffset};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::AdsRequest;

fn read(index_offset: IndexOffset) -> Result<[u8; 4], AdsReturnCode> {
    match u32::from(index_offset) {
        0 => Ok(21.5_f32.to_le_bytes()), // Temperature
        4 => Ok(1.2_f32.to_le_bytes()),  // Pressure
        _ => Err(AdsReturnCode::AdsErrDeviceInvalidOffset),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;

    for request in server.incoming() {
        match request {
            AdsRequest::Read { index_offset, responder, .. } => match read(index_offset) {
                Ok(data) => responder.ok(data)?,
                Err(code) => responder.err(code)?,
            },
            AdsRequest::SumRead { items, responder } => {
                responder.ok(items.iter().map(|item| read(item.index_offset())))?;
            }
            _ => {}
        }
    }

    Ok(())
}
```

| Request              | Result for each item                   |
|----------------------|----------------------------------------|
| `SumRead`            | The data                               |
| `SumWrite`           | `()`                                   |
| `SumReadWrite`       | The data                               |
| `SumAddNotification` | `()`, and `ok` returns the `Notifier`s |

## Answering later

The loop handles one request at a time, so a slow answer holds up the others. Move the responder to
another thread to answer it there:

```rust,no_run
use std::fs;
use std::thread;
use std::time::Duration;
use tcads_server::core::AdsReturnCode;
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;

    for request in server.incoming() {
        if let AdsRequest::Read { responder, .. } = request {
            thread::spawn(move || match fs::read("recipe.txt") {
                Ok(data) => responder.ok(data),
                Err(_) => responder.err(AdsReturnCode::AdsErrDeviceNotFound),
            });
        }
    }

    Ok(())
}
```

## Stopping the server

`incoming` waits for requests until the connection ends. To stop it from another thread, use a
`ShutdownToken`. This server stops when you press Enter:

```rust,no_run
use std::io;
use std::thread;
use std::time::Duration;
use tcads_server::core::AdsState;
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;

    let token = server.shutdown_token();
    thread::spawn(move || {
        io::stdin().read_line(&mut String::new()).ok();
        token.shutdown();
    });

    for request in server.incoming() {
        if let AdsRequest::ReadState(responder) = request {
            responder.ok(AdsState::Run, 0)?;
        }
    }

    server.join()?;
    Ok(())
}
```

Clients that still wait for an answer get the error `AdsErrDeviceAborted`, and all subscriptions end.
`join` waits until the last messages are sent, then returns an error if the connection was lost.

## Using Tokio

With the `tokio` feature, `bind`, `recv` and `join` are async. `ok`, `err` and `notify` need no `.await`:

```rust,no_run
use std::time::Duration;
use tcads_server::core::AdsState;
use tcads_server::devices::tokio::AdsDevice;
use tcads_server::tasks::AdsRequest;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut server = AdsDevice::bind(26777, Duration::from_secs(5)).await?;

    loop {
        tokio::select! {
            request = server.recv() => {
                if let AdsRequest::ReadState(responder) = request? {
                    responder.ok(AdsState::Run, 0)?;
                }
            }
            _ = tokio::signal::ctrl_c() => break,
        }
    }

    server.shutdown();
    server.join().await?;
    Ok(())
}
```

This server stops when you press Ctrl+C. There is no `incoming`, so call `recv` in a loop.

## Important notes

- **Always set a timeout.** `None` waits forever for the router.
- **A port can only be used once.** If another device has it, `bind` returns `PortConnectClosed`.
- **The server doesn't reconnect by itself.** When the connection ends, `incoming` ends too. Call `bind`
  again.
- **An error from `notify` can mean that only this subscription has ended.** Don't stop the server because
  of it.
- **Clients can miss notifications.** A subscription holds 10,000 values that are not sent yet, then drops
  the oldest. `missed` tells you how many, and `set_limit` changes the number. The AMS router can also
  drop messages if you send too fast, and only the TwinCAT system log shows it, as `MailboxFull`. For
  fast data, send a `NotificationBatch` every millisecond or slower.
- **A busy server refuses requests.** When 10,000 requests or 256 MiB wait for an answer, clients get the
  error `AdsErrDeviceBusy`.
- **The API can change** until version 1.0.

## Further reading

- [Example 46][example], a counter server with a PLC program that uses it
- Guides: [connect without a local router][routes], and [connect over Unix domain sockets][uds] on
  Beckhoff RT Linux and TwinCAT/BSD
- [`tcads-client`](https://docs.rs/tcads-client), for devices that act as clients
- Beckhoff's [introduction to ADS][ads]

[example]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/46_server_basic.rs
[routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
[uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
[ads]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html
[specification]: https://infosys.beckhoff.com/english.php?content=../content/1033/tc3_grundlagen/116159883.html&id=4295072484284507589
