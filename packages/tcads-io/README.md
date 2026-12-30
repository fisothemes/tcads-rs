[![Crates.io](https://img.shields.io/crates/v/tcads-io.svg)](https://crates.io/crates/tcads-io)
[![Documentation](https://docs.rs/tcads-io/badge.svg)](https://docs.rs/tcads-io)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS I/O

This crate is a transport layer for the TwinCAT ADS protocol. It sends and receives AMS frames over any
connection, such as TCP, a Unix domain socket or your own. You can build your own client, server or other
abstraction on top of it.

ADS sits on top of AMS. AMS frames carry requests and responses, either between ADS devices or between your
program and the router itself:

| Layer     | What it does                                              | Crate                                      |
|-----------|-----------------------------------------------------------|--------------------------------------------|
| ADS       | Requests and responses between devices, and notifications | [`tcads-core`](https://docs.rs/tcads-core) |
| AMS       | Frames, and requests and responses of the router          | [`tcads-core`](https://docs.rs/tcads-core) |
| Transport | Carries the frames                                        | `tcads-io`                                 |

If you only want to use ADS, [`tcads-client`](https://docs.rs/tcads-client) and
[`tcads-server`](https://docs.rs/tcads-server) are built on this crate. They already match responses to
requests and handle notifications for you.

## Installation

```toml
[dependencies]
tcads-io = "0.3.0-alpha.1"
```

The types from `tcads-core`, such as `AmsFrame`, are included as `tcads_io::core`. This crate is also part
of [`tcads`](https://docs.rs/tcads), as `tcads::io`.

| Feature    | Default | Adds                                          |
|------------|---------|-----------------------------------------------|
| `blocking` | yes     | `tcads_io::blocking`, for `std::io`           |
| `tokio`    | no      | `tcads_io::tokio`, for Tokio                  |
| `futures`  | no      | `tcads_io::futures`, for other async runtimes |

## Sending and receiving frames

An `AmsStream` sends and receives one `AmsFrame` at a time. `TcpAmsStream` is the one for TCP. This program
asks the PLC for its state:

```rust,no_run
use std::time::Duration;
use tcads_io::blocking::TcpAmsStream;
use tcads_io::core::AmsAddr;
use tcads_io::core::protocol::{
    AdsReadStateRequest, AdsReadStateResponse, PortConnectRequest, PortConnectResponse,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = TcpAmsStream::connect("127.0.0.1:48898")?;
    stream.set_read_timeout(Duration::from_secs(5))?;

    // AMS: ask the router for an address
    stream.write_frame(&PortConnectRequest::default().into_frame())?;
    let response = PortConnectResponse::try_from(&stream.read_frame()?)?;
    let source = *response.addr();

    // ADS: ask the PLC for its state
    let plc = AmsAddr::new(source.net_id(), 851);
    stream.write_frame(&AdsReadStateRequest::new(plc, source, 1).into_frame())?;
    let response = AdsReadStateResponse::try_from(&stream.read_frame()?)?;

    println!("{:?}", response.ads_state()); // Run

    Ok(())
}
```

`into_frame` puts a request into a frame, and `try_from` gets the response out of one.

The last argument of `AdsReadStateRequest::new` is the invoke ID. You choose it, and the response has the
same one.

The command in the frame's header says what the frame carries:

| `AmsCommand`         | Request                                                           | Response                               |
|----------------------|-------------------------------------------------------------------|----------------------------------------|
| `AdsCommand`         | Any ADS request, such as reading the CPU settings from port `200` | The ADS response                       |
| `PortConnect`        | Registers a port at the router                                    | Your AMS address                       |
| `PortClose`          | Gives the port back                                               | None, the router closes the connection |
| `GetLocalNetId`      | Asks for the router's AMS Net ID                                  | The AMS Net ID                         |
| `GetRuntimeType`     | Asks which kind of TwinCAT system it is                           | The type                               |
| `RouterNotification` | None, the router sends it when its state changes                  | The new state of the router            |

`AdsCommand` is ADS inside AMS. ADS notifications use it too, and arrive without a new request. All others are
AMS without ADS, between your program and the router.

Requests to the router only work with a router on your computer. A router on another computer closes the
connection.

## Reading and writing at the same time

Frames can arrive at any moment, for example with notifications. Split the stream, so that one thread can
read while another one writes:

```rust,no_run
use std::thread;
use std::time::Duration;
use tcads_io::blocking::TcpAmsStream;
use tcads_io::core::protocol::PortConnectRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stream = TcpAmsStream::connect("127.0.0.1:48898")?;
    let (reader, mut writer) = stream.try_split()?;

    // Print the command of each frame that arrives
    thread::spawn(move || {
        for frame in reader.incoming() {
            match frame {
                Ok(frame) => println!("{:?}", frame.header().command()),
                Err(err) => {
                    eprintln!("{err}");
                    break;
                }
            }
        }
    });

    writer.write_frame(&PortConnectRequest::default().into_frame())?;

    thread::sleep(Duration::from_secs(1));
    Ok(())
}
```

`incoming` ends when the connection is closed. The reader and the writer both have a buffer, so splitting is
also faster if you read many frames.

## Sending several frames together

`write_frames` sends several frames at once, which takes fewer system calls than sending each one:

```rust
use std::io;
use tcads_io::blocking::AmsWriter;
use tcads_io::core::AmsAddr;
use tcads_io::core::protocol::AdsReadStateRequest;

/// Asks two PLC runtimes for their state. The port is also the invoke ID.
fn request_states(writer: &mut AmsWriter, source: AmsAddr) -> io::Result<()> {
    let requests = [851, 852].map(|port| {
        let plc = AmsAddr::new(source.net_id(), port);
        AdsReadStateRequest::new(plc, source, port.into()).into_frame()
    });

    writer.write_frames(&requests)
}
```

To collect frames from different places, use `queue_frame` for each one and then `flush`.

## Using async

The `tokio` module has the same types, with `.await`:

```rust,no_run
use std::time::Duration;
use tcads_io::core::protocol::{PortConnectRequest, PortConnectResponse};
use tcads_io::tokio::TcpAmsStream;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stream = TcpAmsStream::connect("127.0.0.1:48898").await?;
    let (mut reader, mut writer) = stream.into_split();

    writer.write_frame(&PortConnectRequest::default().into_frame()).await?;

    let frame = tokio::time::timeout(Duration::from_secs(5), reader.read_frame()).await??;
    println!("{}", PortConnectResponse::try_from(&frame)?.addr());

    Ok(())
}
```

There is no `incoming`, so call `read_frame` in a loop.

The `futures` module is for other runtimes. It has no `connect`, so open the connection with your runtime
and give it to `AmsStream::new`. It must implement `AsyncRead` and `AsyncWrite` from the `futures` crate.

## Choosing the transport

| Transport          | How to connect           | Where it's used                          |
|--------------------|--------------------------|------------------------------------------|
| TCP                | `TcpAmsStream::connect`  | Windows, and routers on other computers  |
| Unix domain socket | `UnixAmsStream::connect` | [Beckhoff RT Linux and TwinCAT/BSD][uds] |
| Your own           | `AmsStream::new`         | Anywhere                                 |

Your own transport can be anything that implements `Read` and `Write`, such as a TLS connection or a serial
port. In tests, you can use a buffer in memory:

```rust
use std::io::Cursor;
use tcads_io::blocking::AmsStream;
use tcads_io::core::protocol::PortConnectRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = AmsStream::new(Cursor::new(Vec::new()));

    let sent = PortConnectRequest::default().into_frame();
    stream.write_frame(&sent)?;

    stream.get_mut().set_position(0); // Back to the start
    let received = stream.read_frame()?;

    assert_eq!(sent, received);
    Ok(())
}
```

If your transport has separate halves for reading and writing, give them to `AmsReader::new` and
`AmsWriter::new`.

## Important notes

- **The next frame may not be your response.** A notification or the response to another request can arrive
  first, so compare the invoke ID.
- **Close the connection after a read timeout**, because a part of a frame may be lost. The async `AmsReader`
  doesn't have this problem: the next `read_frame` carries on with the same frame.
- **A connection can end in the middle of a frame.** You then get an `UnexpectedEof` error. `incoming` only
  ends without an error if the last frame was complete.
- **Frames can have up to 64 MiB of data.** Reading a larger one gives an error.
- **Turn off Nagle's algorithm** with `set_nodelay(true)` if you give your own `TcpStream` to
  `AmsStream::new`. It delays small frames. `connect` does this for you.
- **The API can change** until version 1.0.

## Further reading

- [Examples][examples] 01 to 04, which send and receive frames
- Guides: [connect without a local router][routes], and [connect over Unix domain sockets][uds]
- [`tcads-core`](https://docs.rs/tcads-core), for the frames and all requests and responses
- Beckhoff's [introduction to ADS][ads] and [structure of an AMS/TCP frame][specification]

[examples]: https://github.com/fisothemes/tcads-rs/tree/master/examples/src/bin
[routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
[uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
[ads]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html
[specification]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/115845259.html
