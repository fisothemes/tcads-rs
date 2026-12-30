# Connecting over Unix domain sockets

On Beckhoff RT Linux and TwinCAT/BSD, the AMS router doesn't use TCP for programs on the same computer. It
uses a Unix domain socket, which is a file that programs connect to:

```text
/run/ams/tcsyssrv.ams.sock
```

You usually don't have to do anything. `connect`, `connect_local` and `bind` find the socket by themselves, so
the same code works on Windows, RT Linux and TwinCAT/BSD.

If the socket doesn't exist or refuses the connection, they use TCP at `127.0.0.1:48898` instead. Any other
error is returned.

> [!IMPORTANT]
> Not every user may open the socket. If you get "Permission denied", see
> [If it doesn't work](#if-it-doesnt-work).

## Choosing the socket yourself

Use `connect_uds` if the socket is at another path, or if you never want to use TCP:

```rust
use std::time::Duration;
use tcads::client::devices::blocking::{AdsDevice, AdsRuntime};
use tcads::core::AmsAddr;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let device = AdsDevice::connect_uds("/run/ams/tcsyssrv.ams.sock", Duration::from_secs(5))?;

    let target = AmsAddr::new(device.get_local_net_id()?, 851);
    let plc = AdsRuntime::new(device, target);

    let count: u32 = plc.read_value("MAIN.nCount")?;
    println!("{count}");

    Ok(())
}
```

A server uses `bind_uds`, with its port:

```rust
use std::time::Duration;
use tcads::core::AdsState;
use tcads::server::devices::blocking::AdsDevice;
use tcads::server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = AdsDevice::bind_uds("/run/ams/tcsyssrv.ams.sock", 26777, Duration::from_secs(5))?;

    for request in server.incoming() {
        if let AdsRequest::ReadState(responder) = request {
            responder.ok(AdsState::Run, 0)?;
        }
    }

    Ok(())
}
```

> [!IMPORTANT]
> `connect_uds` and `bind_uds` only exist on Unix systems. Code that uses them doesn't compile on Windows.

> [!NOTE]
> The timeout of the blocking `connect_uds` and `bind_uds` doesn't cover opening the socket, because Rust has
> no timeout for that. It covers everything after it. The Tokio versions cover both.

## Sending AMS frames yourself

[`tcads-io`](https://docs.rs/tcads-io) has `UnixAmsStream`, which sends and receives AMS frames over the
socket:

```rust
use tcads::io::blocking::UnixAmsStream;

let stream = UnixAmsStream::connect("/run/ams/tcsyssrv.ams.sock")?;
```

## If it doesn't work

**"Permission denied":** your user isn't allowed to open the socket. Look at its permissions:

```sh
ls -l /run/ams/tcsyssrv.ams.sock
```

```text
srwxrwx--- 1 root tcads 0 Dec 30 04:17 /run/ams/tcsyssrv.ams.sock
```

Here, only `root` and the members of the group `tcads` can open it. Add your user to the group that you see,
then log out and in again:

```sh
sudo usermod -aG tcads <user>
```

**"Disconnected" or "Connection refused":** the socket doesn't exist or refused the connection, so TCP was
tried instead. On Beckhoff RT Linux, TCP is only for other computers, so that fails too. Check that TwinCAT is
running.

**The router is on another computer:** use `connect_remote` or `bind_remote`, see
[Connecting without a local AMS router](static-routes.md).
