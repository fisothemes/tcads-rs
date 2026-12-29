# TwinCAT ADS Server

The server layer for the **TwinCAT AMS/ADS** protocol.

This crate lets a Rust program act as an ADS device. It registers a port on an AMS router and
hands you each ADS request that clients send to that port, together with a responder that answers
it. Any ADS client, such as TwinCAT or `tcads-client`, can then talk to your program like any other
device: read and write its data, subscribe to changes, or change its state.

> **Work in progress.** The API may still change.

## Features

- **Every ADS command** - device info, state, read, write, read/write, write control,
  notifications, and sum commands.
- **Exactly one answer per request** - `ok` and `err` consume the responder. One that is dropped
  without an answer replies `AdsErrDeviceAborted`, so a client does not wait for its timeout.
- **Answers checked at compile time** - `Responder<T>` knows which response it sends, so answering
  a write with read data does not compile.
- **Notifications** - accepting a subscription gives you a `Notifier` that sends its samples. You
  decide what to send and when. The crate looks after the handles, and ends the subscriptions of
  clients that disappear.
- **Bad requests handled for you** - requests that do not parse are answered before they reach your
  code.
- **Blocking and Tokio** - the two devices use the same requests, responders and notifiers, so code
  that answers requests works with both.
- **Clean shutdown** - by call, from another thread with a `ShutdownToken`, or by dropping the
  device. Clients are told either way.

## Feature Flags

| Flag       | Default | What it enables                                                 |
|------------|---------|-----------------------------------------------------------------|
| `blocking` | Yes     | `std::net` sockets and background threads (`devices::blocking`) |
| `tokio`    | No      | Tokio sockets and background tasks (`devices::tokio`)           |

Both can be enabled at the same time.

## Crate Layout

```text
tcads-server/
  ├── devices/
  │     └── ads_device/            # AdsDevice, Incoming, ShutdownToken
  ├── tasks/
  │     ├── request.rs             # AdsRequest: everything your server can receive
  │     ├── responder/             # Responder<T>, and the `ok` of each command
  │     ├── notifier.rs            # Notifier: samples of one subscription
  │     ├── notification_batch.rs  # NotificationBatch: samples of many at once
  │     ├── load.rs                # Limits how much the waiting requests take up
  │     ├── outgoing.rs            # What waits to be sent, and the limit on samples
  │     ├── registry.rs            # Unanswered requests and open subscriptions
  │     ├── sum.rs                 # Parses sum commands
  │     ├── dispatch.rs            # What the reader does with each frame
  │     ├── frame_sender.rs        # The queue to the writer
  │     ├── blocking/              # Reader and writer threads
  │     └── tokio/                 # Reader and writer tasks
  └── error.rs
```

## Quick Start

Most users get this crate through [`tcads`][tcads] as `tcads::server`.

```rust,no_run
use std::time::Duration;
use tcads_core::{AdsDeviceVersion, AdsState};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::blocking::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
    println!("Serving at {}", server.source());

    for request in server.incoming() {
        match request {
            AdsRequest::ReadDeviceInfo(resp) => {
                resp.ok(AdsDeviceVersion::new(0, 2, 2), "Rust Server")?
            }
            AdsRequest::ReadState(resp) => resp.ok(AdsState::Run, 0)?,
            // Dropped responders answer AdsErrDeviceAborted
            _ => {}
        }
    }

    server.join()?;
    Ok(())
}
```

### Binding

Binding registers an **AMS port** on an AMS router. It does not open a TCP port on your machine:
clients reach the server through the router, by its AMS address.

| Method        | Connects to                                                                    |
|---------------|--------------------------------------------------------------------------------|
| `bind`        | The local router: the Unix domain socket first on Unix, then `127.0.0.1:48898` |
| `bind_tcp`    | A router at an address you give, over TCP                                      |
| `bind_uds`    | A local router over a Unix domain socket at a path you give (Unix only)        |
| `bind_remote` | A router on another machine, when there is no local one. Needs a static route  |
| `new`         | Any stream of your own                                                         |

See [Connecting without a local AMS router][routes] for setting up a static route, and
[Connecting over Unix Domain Sockets][uds] for RT Linux and TwinCAT/BSD.

### Reading and writing data

Requests with a body have named fields. Skip the ones you do not need with `..`.

```rust,no_run
use tcads_core::{AdsReturnCode, IndexGroup};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::blocking::AdsRequest;

const MEMORY: IndexGroup = IndexGroup::new(0x4020);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, None)?;
    let mut memory = vec![0u8; 64];

    for request in server.incoming() {
        match request {
            AdsRequest::Read { index_group, index_offset, length, responder }
                if index_group == MEMORY =>
            {
                let start = u32::from(index_offset) as usize;
                match memory.get(start..start + length as usize) {
                    Some(bytes) => responder.ok(bytes)?,
                    None => responder.err(AdsReturnCode::AdsErrDeviceInvalidSize)?,
                }
            }
            AdsRequest::Write { index_group, index_offset, data, responder }
                if index_group == MEMORY =>
            {
                let start = u32::from(index_offset) as usize;
                match memory.get_mut(start..start + data.len()) {
                    Some(bytes) => {
                        bytes.copy_from_slice(&data);
                        responder.ok()?
                    }
                    None => responder.err(AdsReturnCode::AdsErrDeviceInvalidSize)?,
                }
            }
            _ => {}
        }
    }

    Ok(())
}
```

The `length` of a read is usually the size of the client's buffer, so sending fewer bytes is
normal. `ReadWrite` carries both `read_length` and `data`, and answers like `Read`.

`WriteControl` asks your device to change its ADS state. Keep the state yourself, report it on
`ReadState`, and use `err` to refuse a change.

### Notifications

Answer `AddNotification` with `ok` to accept a subscription. It returns a `Notifier`, and the
subscription lasts until you drop it or the client leaves. This server sends the new value to every
subscriber when a client writes it:

```rust,no_run
use tcads_server::devices::blocking::{AdsDevice, NotificationBatch, Notifier};
use tcads_server::tasks::blocking::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, None)?;
    let mut value = vec![0u8; 4];
    let mut notifiers: Vec<Notifier> = Vec::new();

    for request in server.incoming() {
        match request {
            AdsRequest::AddNotification { responder, .. } => {
                let notifier = responder.ok()?;
                // Clients expect a first sample right after subscribing
                let _ = notifier.notify(&value);
                notifiers.push(notifier);
            }
            // The client unsubscribed, or is gone
            AdsRequest::NotificationClosed { handle, .. } => {
                notifiers.retain(|n| n.handle() != handle);
            }
            AdsRequest::Write { data, responder, .. } if !data.is_empty() => {
                value = data;
                responder.ok()?;

                let mut batch = NotificationBatch::new();
                for notifier in &notifiers {
                    batch.push(notifier, &value)?;
                }
                batch.send()?;
            }
            _ => {}
        }
    }

    Ok(())
}
```

`NotificationBatch` sends each client one frame with all of its samples and a shared timestamp. Use
it for values that belong together. Otherwise `notify` is enough: samples for the same client that
are still waiting to be sent are merged into one frame, and each keeps its own timestamp.

To send at an interval instead, move the `Notifier` to its own thread. The client's wishes are in
the request's `attributes`:

```rust,no_run
use std::thread;
use std::time::Duration;
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::blocking::AdsRequest;

fn read_sensor() -> [u8; 4] {
    [0; 4]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, None)?;

    for request in server.incoming() {
        if let AdsRequest::AddNotification { attributes, responder, .. } = request {
            let notifier = responder.ok()?;
            // Clients can ask for a cycle time of 0
            let cycle = attributes.cycle_time().max(Duration::from_millis(1));

            // Ends by itself when the client leaves or the server stops
            thread::spawn(move || {
                while notifier.notify(read_sensor()).is_ok() {
                    thread::sleep(cycle);
                }
            });
        }
    }

    Ok(())
}
```

Four things to know:

- An empty sample means "this subscription has ended" to a client, so `notify` refuses empty data.
- `notify` returns `Error::NotificationClosed` when only that subscription has ended. The server
  and its other subscriptions carry on, so do not let a `?` on it stop your main loop.
- A subscription holds up to 10,000 samples that are not sent yet. When you send faster than the
  connection can carry, the oldest ones are dropped. `Notifier::missed` counts them, and
  `Notifier::set_limit` changes how many are held.
- `Ok` from `notify` means that the sample is queued, not that it arrived. TwinCAT's router drops
  messages when too many wait to be delivered. Neither side gets an error, but TwinCAT's log has a
  `MailboxFull` warning with the client's port as the target. In tests against a local router, that
  took a call every 20 µs or faster, or a burst of 10 MB or more. A very busy CPU can make it
  happen sooner. For fast data, collect the samples and send a `NotificationBatch` every
  millisecond or slower.

### Sum commands

A sum command packs many reads, writes or subscriptions into one request. It arrives as one variant
with a list of `items`, and `ok` takes one result per item, so one item can fail while the others
succeed.

```rust,no_run
use tcads_core::{AdsReturnCode, IndexGroup, IndexOffset};
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::blocking::AdsRequest;

fn read(group: IndexGroup, offset: IndexOffset) -> Result<Vec<u8>, AdsReturnCode> {
    match (u32::from(group), u32::from(offset)) {
        (0x4020, 0) => Ok(vec![1, 2, 3, 4]),
        (0x4020, _) => Err(AdsReturnCode::AdsErrDeviceInvalidOffset),
        _ => Err(AdsReturnCode::AdsErrDeviceInvalidGrp),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, None)?;

    for request in server.incoming() {
        match request {
            AdsRequest::Read { index_group, index_offset, responder, .. } => {
                match read(index_group, index_offset) {
                    Ok(data) => responder.ok(data)?,
                    Err(code) => responder.err(code)?,
                }
            }
            AdsRequest::SumRead { items, responder } => {
                responder.ok(items.iter().map(|i| read(i.index_group(), i.index_offset())))?;
            }
            _ => {}
        }
    }

    Ok(())
}
```

| Variant              | Command                      | `ok` takes, per item          |
|----------------------|------------------------------|-------------------------------|
| `SumRead`            | `0xF080`, `0xF083`, `0xF084` | The data                      |
| `SumWrite`           | `0xF081`                     | `()`                          |
| `SumReadWrite`       | `0xF082`                     | The data                      |
| `SumAddNotification` | `0xF085`                     | `()`, returns the `Notifier`s |

A sum delete (`0xF086`) is answered for you, and arrives as one `NotificationClosed` per
subscription that ended.

Many clients use sum commands to save round trips, so support them if you can. A
server that does not should answer with `err(AdsErrDeviceSrvNotSupp)`.

### Answering later

A responder can be moved to another thread, so a slow request does not hold up the rest.

```rust,no_run
use std::thread;
use tcads_server::devices::blocking::AdsDevice;
use tcads_server::tasks::blocking::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, None)?;

    for request in server.incoming() {
        if let AdsRequest::Read { length, responder, .. } = request {
            thread::spawn(move || {
                let data = vec![0u8; length as usize]; // Fetch it from somewhere slow
                let _ = responder.ok(data);
            });
        }
    }

    Ok(())
}
```

If you need to do other work between requests on the same thread, use `recv_timeout` or `try_recv`
instead of `incoming`.

### Stopping

`incoming()` blocks while it waits, so stop it from another thread with a `ShutdownToken`.

```rust,no_run
use std::thread;
use tcads_server::devices::blocking::AdsDevice;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind(26777, None)?;

    // Stop when Enter is pressed
    let token = server.shutdown_token();
    thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        token.shutdown();
    });

    for request in server.incoming() {
        // ...
    }

    server.join()?; // Why the connection ended
    Ok(())
}
```

Shutting down does the following, in this order:

1. Answers already given go out.
2. Requests without an answer are answered `AdsErrDeviceAborted`.
3. Every subscriber gets an empty sample, which ends its subscription.
4. The port is closed, and the router ends the connection.

Dropping the `AdsDevice` does the same, but does not wait for it to finish. Call `shutdown` and
`join` if your program is about to exit, or if you want to bind the same port again.

After a shutdown, a responder or notifier you still hold returns `Error::Disconnected`. Requests
that were still queued are never handed to you, so a write whose client was told it failed is not
applied. The same goes for a lost connection.

### Tokio

`devices::tokio::AdsDevice` works like the blocking one. `bind`, `recv` and `join` are async.
Answering a request and sending a sample only put a frame in a queue, so they need no `.await`.

```rust,no_run
use std::time::Duration;
use tcads_core::AdsState;
use tcads_server::devices::tokio::AdsDevice;
use tcads_server::tasks::tokio::AdsRequest;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut server = AdsDevice::bind(26777, Duration::from_secs(5)).await?;

    loop {
        tokio::select! {
            request = server.recv() => match request? {
                AdsRequest::ReadState(resp) => resp.ok(AdsState::Run, 0)?,
                AdsRequest::Read { length, responder, .. } => {
                    // Answer from a task, so a slow request does not hold up the rest
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        let _ = responder.ok(vec![0u8; length as usize]);
                    });
                }
                _ => {}
            },
            _ = tokio::signal::ctrl_c() => break,
        }
    }

    server.shutdown();
    server.join().await?;
    Ok(())
}
```

It has no `incoming` or `recv_timeout`. Call `recv` in a loop, and wrap it in
`tokio::time::timeout` for a limit on the wait. `recv` is cancel safe, so no request is lost in
`select!`.

A dropped device needs the runtime to send its last frames, so call `shutdown` and `join` before
your program exits.

## How the connection works

An `AdsDevice` has one connection to the router and two threads (Tokio: two tasks):

- The **writer** sends frames in the order they were queued.
- The **reader** turns incoming frames into `AdsRequest`s. It answers some of them itself:

  | Request                                                  | Answer                         |
  |----------------------------------------------------------|--------------------------------|
  | Ends a subscription                                      | `Ok`, and you are told         |
  | Ends a subscription of another client, or an unknown one | `AdsErrDeviceNotifyHndInvalid` |
  | Any other request, while too much waits, see below        | `AdsErrDeviceBusy`             |
  | Does not parse, or carries an error or the response flag | `AdsErrDeviceInvalidParm`      |
  | A sum read whose answer would not fit in a frame         | `AdsErrDeviceInvalidSize`      |
  | An unknown command                                       | `AdsErrDeviceSrvNotSupp`       |

A request waits from its arrival until its answer is written. When 10,000 of them wait on one
connection, or they take up 256 MiB, the server refuses new ones with `AdsErrDeviceBusy`. That
counts the data they carry and the length of the answer they ask for, so a client cannot fill the
memory by never reading its answers. At twice these limits, requests are dropped without an answer.

A client that disappears without unsubscribing is noticed when the router returns the next sample
sent to it. All of its subscriptions end at that point.

`AdsDevice` has a single owner and is not `Clone`. `Responder`, `Notifier` and `ShutdownToken` can
all be moved to other threads.

## Errors

Every fallible call returns `tcads_server::Result<T>`. These are the errors you are most likely to
handle yourself:

| Error                | Meaning                                                           |
|----------------------|-------------------------------------------------------------------|
| `PortConnectClosed`  | The router refused the port, usually because it is already in use |
| `PortConnectTimeout` | The router did not answer                                         |
| `Disconnected`       | The connection has ended, or the server was shut down             |
| `NotificationClosed` | That subscription has ended, but the server carries on            |
| `Timeout`            | `recv_timeout` received nothing in time                           |

> This crate is a work in progress and its API will change.

[tcads]: https://github.com/fisothemes/tcads-rs/tree/master/packages/tcads
[routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
[uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
