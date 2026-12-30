# Connecting without a local AMS router

Every AMS frame goes through an AMS router. If your computer has no TwinCAT, it has no router, so your
program connects to the router on the other computer instead.

That router only accepts frames from AMS Net IDs it knows. So you choose a Net ID for your program, and add
it to the other computer as a static route.

This guide calls the other computer the target. The examples use these addresses:

|               | IP address      | AMS Net ID          |
|---------------|-----------------|---------------------|
| Your computer | `192.168.1.10`  | `192.168.1.10.1.1`  |
| The target    | `192.168.1.120` | `192.168.1.120.1.1` |

## 1. Find the target's AMS Net ID

| Target      | Where to find it                                                               |
|-------------|--------------------------------------------------------------------------------|
| Windows     | Right-click the TwinCAT icon in the taskbar, and open **About TwinCAT System** |
| Windows CE  | Open the **Beckhoff CX Configuration Tool**, and look at the **General** tab   |
| TwinCAT/BSD | Log in on the console, which shows it at the top                               |

> [!TIP]
> You can also skip this step, see [Connect a client](#4-connect-a-client).

## 2. Choose your address

- **AMS Net ID:** choose any six numbers from `0` to `255` that no other route on the target uses. Most
  people take their IP address and add `.1.1`. It's only a name, so it doesn't have to match your IP address.
- **Port:** choose one from `32768` for a client, or `26000` to `26999` for a server. The
  [ADS specification][ports] lists the ports.

## 3. Add the route

Open `StaticRoutes.xml` on the target:

| Target                     | Folder                                                            |
|----------------------------|-------------------------------------------------------------------|
| Windows, 3.1.4024          | `C:\TwinCAT\3.1\Target\`                                          |
| Windows, 3.1.4026          | `C:\Program Files (x86)\Beckhoff\TwinCAT\3.1\Target\`             |
| Windows, user-mode runtime | `C:\ProgramData\Beckhoff\TwinCAT\3.1\Runtimes\<name>\3.1\Target\` |
| Windows CE                 | `\Hard Disk\TwinCAT\3.1\Target\`                                  |
| Beckhoff RT Linux          | `/etc/TwinCAT/3.1/Target/`                                        |
| TwinCAT/BSD                | `/usr/local/etc/TwinCAT/3.1/Target/`                              |

Add your route inside `RemoteConnections`, next to the ones that are already there:

```xml
<?xml version="1.0"?>
<TcConfig xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
          xsi:noNamespaceSchemaLocation="C:\TwinCAT3\Config\TcConfig.xsd">
  <RemoteConnections>
    <Route>
      <Name>MyProgram</Name>
      <Address>192.168.1.10</Address>
      <NetId>192.168.1.10.1.1</NetId>
      <Type>TCP_IP</Type>
      <Flags>0</Flags>
    </Route>
  </RemoteConnections>
</TcConfig>
```

| Element   | What to enter                                          |
|-----------|--------------------------------------------------------|
| `Name`    | Any name, but not an empty one                         |
| `Address` | The IP address of your computer, as the target sees it |
| `NetId`   | The AMS Net ID that you chose                          |
| `Type`    | `TCP_IP`                                               |
| `Flags`   | `0`                                                    |

> [!WARNING]
> A route gives your computer full access to the target, including its files and programs. Only add
> computers that you trust.

Then restart TwinCAT on the target: switch to Config mode, and back to Run mode.

> [!WARNING]
> This stops the PLC and everything it controls. Make sure that this is safe first.

## 4. Connect a client

Use `connect_remote`, with the address of the target's router. `48898` is its TCP port:

```rust
use std::time::Duration;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::core::AmsAddr;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source: AmsAddr = "192.168.1.10.1.1:33000".parse()?; // Your program
    let target: AmsAddr = "192.168.1.120.1.1:851".parse()?; // The PLC

    let plc = AdsRuntime::connect_remote(
        "192.168.1.120:48898", // The router of the target
        source,
        target,
        Duration::from_secs(5),
    )?;

    let count: u32 = plc.read_value("MAIN.nCount")?;
    println!("{count}");

    Ok(())
}
```

If you don't know the target's AMS Net ID, use `AmsAddr::from_local(851)` as the target. It means the
computer whose router you connect to.

Clients with a fixed port, such as `AdsLogger` and `AdsSystemService`, only need the AMS Net ID. For them,
use `AmsNetId::local()`.

## 5. Connect a server

Use `bind_remote`. Clients on the target reach this server at `192.168.1.10.1.1:26777`:

```rust
use std::time::Duration;
use tcads::core::{AdsState, AmsAddr};
use tcads::server::devices::blocking::AdsDevice;
use tcads::server::tasks::AdsRequest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source: AmsAddr = "192.168.1.10.1.1:26777".parse()?;
    let server = AdsDevice::bind_remote("192.168.1.120:48898", source, Duration::from_secs(5))?;

    for request in server.incoming() {
        if let AdsRequest::ReadState(responder) = request {
            responder.ok(AdsState::Run, 0)?;
        }
    }

    Ok(())
}
```

This server never receives `AdsRequest::RouterState`, because only a local router reports its state.

> [!IMPORTANT]
> Each program needs its own route with its own AMS Net ID, even if they run on the same computer. Inside
> one program, clients can share a connection: clone the `AdsDevice`.

## If it doesn't work

| What happens                                  | Likely cause                                                             |
|-----------------------------------------------|--------------------------------------------------------------------------|
| The connection closes at once                 | The AMS Net ID in `source` isn't in a route, or TwinCAT wasn't restarted |
| The connection closes when you send something | You used `connect` or `bind`. Use `connect_remote` or `bind_remote`      |
| Two programs disturb each other               | They use the same AMS Net ID. Give each one its own route                |

## Further reading

- [Connecting over Unix domain sockets](unix-domain-sockets.md), for a local router on Beckhoff RT Linux and
  TwinCAT/BSD
- [`tcads-client`](https://docs.rs/tcads-client) and [`tcads-server`](https://docs.rs/tcads-server)

[ports]: https://infosys.beckhoff.com/english.php?content=../content/1033/tc3_grundlagen/116159883.html&id=4295072484284507589
