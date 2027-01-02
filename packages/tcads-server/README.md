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
tcads-server = "0.3.0-alpha.1"
```

The types from [`tcads-core`](https://docs.rs/tcads-core), such as `IndexGroup`, are included as
`tcads_server::core`. This crate is also part of [`tcads`](https://docs.rs/tcads), as `tcads::server`.

| Feature    | Default | Adds                                                            |
|------------|---------|-----------------------------------------------------------------|
| `blocking` | yes     | `devices::blocking`, a server that uses threads                 |
| `tokio`    | no      | `devices::tokio`, the same server for async programs            |
| `routing`  | no      | `routing`, an async function for each address. Includes `tokio` |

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
the client gets the error `AdsErrDeviceSrvNotSupp`.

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

To send several values in one frame, use a `NotificationBatch`.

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
`join` waits until the last frames are sent, then returns an error if the connection was lost.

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

## Routing requests to functions

With the feature `routing`, you write an async function for each address instead of one big `match`. This server
has a temperature that clients can read:

```rust,no_run
use std::time::Duration;
use tcads_server::core::AdsDeviceVersion;
use tcads_server::devices::tokio::AdsDevice;
use tcads_server::routing::{AdsDeviceRouter, Data, read, serve};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let router = AdsDeviceRouter::new()
        .device_info("Thermometer", AdsDeviceVersion::new(1, 0, 0))
        .route((0x1000, 0), read(temperature));

    let device = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
    serve(device, router).await?;
    Ok(())
}

async fn temperature() -> Data<f32> {
    Data(21.5)
}
```

`route` connects an address, here index group `0x1000` and index offset `0`, to the function `temperature`. Such a
function is called a handler. `Data` converts its value to the format of the PLC, so an `f32` becomes a `REAL`.

`device_info` sets the name and version that clients see, and is required. `serve` answers requests until the
connection ends. For an address without a route, clients get an error.

A client on the same computer reads it with [`tcads-client`](https://docs.rs/tcads-client):

```rust,no_run
use std::time::Duration;
use tcads_client::core::AmsAddr;
use tcads_client::devices::blocking::AdsDevice;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = AdsDevice::connect(Duration::from_secs(5))?;
    let server = AmsAddr::new(client.get_local_net_id()?, 26777);

    let data = client.read(server, 0x1000.into(), 0.into(), 4)?;
    let temperature = f32::from_le_bytes(data.as_slice().try_into()?);
    println!("{temperature}"); // 21.5

    Ok(())
}
```

`26777` is the port of the server, and `4` is the number of bytes to read.

### Sharing a value

A `Variable` is a value that your program shares with its clients. Pass it to a route, and clients can read it,
write it and subscribe to it. This server has a counter that goes up every second:

```rust,no_run
use std::time::Duration;
use tcads_server::core::AdsDeviceVersion;
use tcads_server::devices::tokio::AdsDevice;
use tcads_server::routing::{AdsDeviceRouter, Variable, serve};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count = Variable::new(0_i32);

    let router = AdsDeviceRouter::new()
        .device_info("Counter", AdsDeviceVersion::new(1, 0, 0))
        .route((0x1000, 0), count.clone());

    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            count.update(|count| *count += 1);
            println!("{}", count.get());
        }
    });

    let device = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
    serve(device, router).await?;
    Ok(())
}
```

The clone has the same value, so the clients and the task work with the same counter. This client sets it to 100
and then prints each new value:

```rust,no_run
use std::time::Duration;
use tcads_client::core::{AdsNotificationAttrib, AdsTransMode, AmsAddr};
use tcads_client::devices::blocking::AdsDevice;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = AdsDevice::connect(Duration::from_secs(5))?;
    let server = AmsAddr::new(client.get_local_net_id()?, 26777);

    client.write(server, 0x1000.into(), 0.into(), 100_i32.to_le_bytes())?;

    let on_change = AdsNotificationAttrib::new(
        4, // Bytes in each notification
        AdsTransMode::ServerOnChange,
        Duration::ZERO,             // Longest delay
        Duration::from_millis(100), // Look for changes every 100 ms
    );
    let (counts, _) = client.add_notification(server, 0x1000.into(), 0.into(), on_change)?;

    for count in counts.iter() {
        println!("{}", i32::from_le_bytes(count.value.as_slice().try_into()?)); // 100, 101, 102, ...
    }

    Ok(())
}
```

The server counts on from 100, because the client changed the value of the `Variable`. Your program can also wait
for such a change, see `changes`.

### Checking what clients write

To refuse a value, write the handlers yourself. This setpoint has to be between 0 and 300:

```rust
use tcads_server::core::{AdsDeviceVersion, AdsReturnCode};
use tcads_server::routing::{AdsDeviceRouter, Data, State, Variable, read};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 4), read(setpoint).write(set_setpoint))
    .with_state(Variable::new(180.0));

async fn setpoint(State(setpoint): State<Variable<f32>>) -> Data<f32> {
    Data(setpoint.get())
}

async fn set_setpoint(
    State(setpoint): State<Variable<f32>>,
    Data(new): Data<f32>,
) -> Result<(), AdsReturnCode> {
    if !(0.0..=300.0).contains(&new) {
        return Err(AdsReturnCode::AdsErrDeviceInvalidData);
    }
    setpoint.update(|setpoint| *setpoint = new);
    Ok(())
}
```

`with_state` takes what your handlers share, and each handler that has a `State` argument gets a clone of it. To
share several values, use a struct that is `Clone`.

`Data` as an argument is the value that the client sent. If a handler returns an error, the client gets it.

### Arguments of a handler

The arguments say what a handler needs from the request. Use as many as you like, in any order:

| Argument                    | Contains                                                          |
|-----------------------------|-------------------------------------------------------------------|
| `Data<T>`                   | The value that the client sent                                    |
| `RawData`                   | The bytes that the client sent                                    |
| `State<S>`                  | A clone of what you passed to `with_state`                        |
| `Client`                    | The address of the client                                         |
| `IndexGroup`, `IndexOffset` | The address that the client uses, for a route that covers several |

`T` can be a number, an array of them, or your own struct with `#[derive(AdsType)]`, see
[Creating PLC types and variables][types].

A route can cover a range of index offsets, such as `(0x1000, 0..100)`, or a whole index group, such as
`IndexGroup::new(0x1000)`.

### Subscriptions

Without a `Variable`, a route needs `subscribe`. `poll` calls a handler in each cycle that the client asks for, but
at most once per millisecond:

```rust
use tcads_server::core::AdsDeviceVersion;
use tcads_server::routing::{AdsDeviceRouter, Data, poll, read};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Thermometer", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 0), read(temperature).subscribe(poll(temperature)));

async fn temperature() -> Data<f32> {
    Data(21.5)
}
```

To send values when they arrive instead, return a stream from the handler, see `Samples`.

Clients can subscribe in two modes, `ServerCycle` and `ServerOnChange`. For all others, they get
`AdsErrDeviceInvalidParm`.

### Running code around handlers

A layer runs before and after handlers, for example to log requests or to limit their time. `layer` adds one to
a handler, a route or an `AdsDeviceRouter`. `merge` adds the routes of one `AdsDeviceRouter` to another. Here,
only the two writes have a time limit:

```rust
use std::time::Duration;
use tcads_server::core::AdsDeviceVersion;
use tcads_server::routing::{AdsDeviceRouter, Data, TimeoutLayer, read, write};

let writes = AdsDeviceRouter::new()
    .route((0x1000, 4), write(set_setpoint))
    .route((0x1000, 8), write(start))
    .layer(TimeoutLayer::new(Duration::from_secs(1)));

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 0), read(temperature))
    .merge(writes);

async fn temperature() -> Data<f32> {
    Data(21.5)
}

async fn set_setpoint(Data(new): Data<f32>) {
    println!("The new setpoint is {new}");
}

async fn start() {
    println!("The oven starts");
}
```

Layers of the crate `tower` work too, such as `ConcurrencyLimitLayer`. To write your own, see `AdsLayer`.

### Order of the requests

An `AdsDeviceRouter` handles the requests of one client one after the other, and those of different clients at
the same time. So a slow handler only holds up the client that called it. Use `concurrent` on a route to
handle its requests at the same time, also for one client.

The guide [Routing ADS requests to functions][routing] has the details, and shows how to write your own arguments
for handlers.

## Important notes

- **Always set a timeout.** `None` waits forever for the router.
- **A port can only be used once.** If another device has it, `bind` returns `PortConnectClosed`.
- **The server doesn't reconnect by itself.** When the connection ends, `incoming` ends too. Call `bind`
  again.
- **An error from `notify` can mean that only this subscription has ended.** Don't stop the server because
  of it.
- **Clients can miss notifications.** A subscription holds 10,000 values that are not sent yet, then drops
  the oldest. `missed` tells you how many, and `set_limit` changes the number. The AMS router can also
  drop frames if you send too fast, and only the TwinCAT system log shows it, as `MailboxFull`. For
  fast data, send a `NotificationBatch` every millisecond or slower.
- **A busy server refuses requests.** When 10,000 requests or 256 MiB wait for an answer, clients get the
  error `AdsErrDeviceBusy`.
- **The API can change** until version 1.0.

## Further reading

- [Example 46][example], a counter server with a PLC program that uses it, and
  [example 50][routing-example], the same server with an `AdsDeviceRouter`
- Guides: [connect without a local router][routes], [connect over Unix domain sockets][uds] on
  Beckhoff RT Linux and TwinCAT/BSD, [route requests to functions][routing], and
  [create PLC types and variables][types]
- [`tcads-client`](https://docs.rs/tcads-client), for devices that act as clients
- Beckhoff's [introduction to ADS][ads]

[example]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/46_server_basic.rs
[routing-example]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/50_server_routing.rs
[routing]: https://github.com/fisothemes/tcads-rs/blob/master/docs/routing-requests.md
[types]: https://github.com/fisothemes/tcads-rs/blob/master/docs/creating-types.md
[routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
[uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
[ads]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html
[specification]: https://infosys.beckhoff.com/english.php?content=../content/1033/tc3_grundlagen/116159883.html&id=4295072484284507589
