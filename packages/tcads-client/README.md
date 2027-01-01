[![Crates.io](https://img.shields.io/crates/v/tcads-client.svg)](https://crates.io/crates/tcads-client)
[![Documentation](https://docs.rs/tcads-client/badge.svg)](https://docs.rs/tcads-client)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS Client

This crate contains `AdsDevice`s that act as clients in the TwinCAT ADS protocol. They request
services from server devices, such as a PLC runtime, the TwinCAT log or the license server.

Each device has an AMS Net ID and an AMS port. Ports should be assigned according to the following table:

| AMS ports      | Used by                                                     |
|----------------|-------------------------------------------------------------|
| 1 to 24999     | Beckhoff's servers, such as `851` for the first PLC runtime |
| 25000 to 25999 | Servers registered with Beckhoff                            |
| 26000 to 26999 | Your own servers                                            |
| 32768 and up   | Clients                                                     |

The [ADS specification][specification] breaks this table down further.

## Installation

```toml
[dependencies]
tcads-client = "0.3.0-alpha.1"
```

This crate is also part of [`tcads`](https://docs.rs/tcads), as `tcads::client`.

| Feature    | Default | Adds                                             |
|------------|---------|--------------------------------------------------|
| `blocking` | yes     | `devices::blocking`, clients that use threads    |
| `tokio`    | no      | `devices::tokio`, the same clients with `.await` |

## Talking to the PLC

The most commonly used client is the `AdsRuntime` device. It reads and writes PLC variables, calls methods
and receives notifications.

Here is how you can use it:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let count: u32 = plc.read_value("MAIN.nCount")?;
    plc.write_value("MAIN.nCount", count + 1)?;

    Ok(())
}
```

### Connecting

`AdsDevice` data exchange and AMS ports are managed by an AMS router. This means you always need a router either on the host or a remote computer. The router is typically installed alongside an XAE or XAR.

The `AdsRuntime` client device has several methods for communicating with its server counterpart. The following table lists them alongside the location of the router and Net ID.

| Function         | Router              | AMS Net ID of the server                      |
|------------------|---------------------|-----------------------------------------------|
| `connect_local`  | On your computer    | The router's own                              |
| `connect`        | On your computer    | The one you choose, such as the one of a UmRT |
| `connect_remote` | On another computer | The one you choose                            |

For `connect_remote`, first [add a route][routes] for your program on the other computer.

### Reading and writing several variables

A sum command reads or writes several variables with one request:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    plc.write_multi_values()
        .push("MAIN.nCount", &10u32)
        .push("MAIN.fbCurrentRecipe.Id", "BATCH_ID_01")
        .execute()?;

    let values = plc.read_multi_values(["MAIN.nCount", "MAIN.fbCurrentRecipe.Id"])?;
    let count: u32 = values.get(0).ok_or("no count")??;
    let recipe: String = values.get(1).ok_or("no recipe")??;

    println!("{count}, {recipe}"); // 10, BATCH_ID_01

    Ok(())
}
```

The values have the same order as the names. If one variable fails, the whole call returns its error.

### Using structs and enums

With [`serde`](https://docs.rs/serde), you can use your own types:

```rust,no_run
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;

#[derive(Debug, Serialize, Deserialize)]
enum Command {
    Idle,
    Heat,
    Cool,
    Mix,
    Pump,
}

#[derive(Debug, Serialize, Deserialize)]
struct Step {
    command: Command,
    target: f64,      // LREAL
    duration_ms: u32, // TIME
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let mut step: Step = plc.read_value("MAIN.fbCurrentRecipe.arSteps[0]")?;
    step.command = Command::Heat;
    step.target = 65.0;
    plc.write_value("MAIN.fbCurrentRecipe.arSteps[0]", &step)?;

    Ok(())
}
```

Struct fields must have the same order as in the PLC, but their names can differ. Enum variants must
have the same names. See [`tcads-serde`][serde] for all types.

### Calling methods

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let (quotient, remainder): (i32, i32) =
        plc.rpc("MAIN.fbMath", "DivideValues", (100i32, 3i32))?;

    println!("{quotient} remainder {remainder}"); // 33 remainder 1

    Ok(())
}
```

Use `()` for no inputs or outputs, the value itself for one, and a tuple/struct/array for several. The outputs
start with the return value, if there is one, followed by the `VAR_OUTPUT` and `VAR_IN_OUT` variables
in the order they are declared. In the PLC, the method needs the pragma
`{attribute 'TcRpcEnable'}`.

#### Methods with pointers

To pass a list of any length to a method, use a pointer with the attribute `TcRpcLengthIs`. It names the
parameter that has the length:

```text
{attribute 'TcRpcEnable'}
METHOD SumValues : DINT
VAR_INPUT
    nCount : UDINT;
    {attribute 'TcRpcLengthIs' := 'nCount'}
    pData : POINTER TO DINT;
END_VAR
VAR
    i : UDINT;
END_VAR

FOR i := 1 TO nCount DO
    SumValues := SumValues + pData[i - 1];
END_FOR
```

In Rust, you pass the length and the values, not an address:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let values = vec![1, 2, 30];
    let sum: i32 = plc.rpc("MAIN.fbMath", "SumValues", (values.len(), values))?;

    println!("{sum}"); // 33

    Ok(())
}
```

What you pass depends on the pointer:

| Pointer                                                                     | Input                                   |
|-----------------------------------------------------------------------------|-----------------------------------------|
| `POINTER TO DINT` with a length                                             | `(3, [1, 2, 30])`                       |
| `POINTER TO DINT` without a length                                          | One value, such as `5`                  |
| `PVOID` with a length                                                       | The length in bytes, then the bytes     |
| `POINTER TO T_Row` with a length, where `T_Row` is an `ARRAY[0..2] OF DINT` | `(2, [[1, 2, 3], [4, 5, 6]])`           |
| `POINTER TO ARRAY[0..2] OF DINT` with a length                              | Not possible, you get `AddressExpected` |

- **The length must be a parameter of its own, before the pointer.** For a member such as `stParam.nLen` or a
  wrong name, TwinCAT ignores the attribute without a warning, and the method takes only one value.
- **An array in `VAR_IN_OUT` needs a type with a name too**, such as `aRow : T_Row`. For an
  `ARRAY[0..2] OF DINT` there, and for a `REFERENCE TO ARRAY`, the PLC wants an address, and you get
  `AddressExpected`.
- **A pointer can also be an output.** You get a list back, such as a `Vec<i32>`. The method must set the
  pointer, for example with `ADR`, otherwise you get whatever is in memory there.

### Receiving notifications

With a notification, the PLC sends you a value when it changes:

```rust,no_run
use std::time::Duration;
use tcads_client::AdsNotification;
use tcads_client::core::AdsTransMode;
use tcads_client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let (count_rx, _) = plc.subscribe_value::<u32>(
        "MAIN.nCount",
        AdsTransMode::ServerOnChange,
        Duration::ZERO, // Maximum delay: send changes at once
        Duration::ZERO, // Cycle time: check as often as possible
    )?;

    for notification in count_rx.iter() {
        let AdsNotification { timestamp, value, .. } = notification?;
        println!("{timestamp}: {value}");
    }

    Ok(())
}
```

The first notification has the current value. The timestamp says when the PLC sampled the value, not
when your program received it. Dropping `count_rx` ends the subscription.

### Detecting changes to the PLC program

`AdsRuntime` looks up a variable once and caches it, so later calls are faster. Variables of the same type share one type description, which keeps the cache small. When the PLC program changes, the cache can be out of date:

| Change                                | What happens                                       | What to do                                         |
|---------------------------------------|----------------------------------------------------|----------------------------------------------------|
| Download                              | Calls and subscriptions return `HandleInvalidated` | Call again, or subscribe again                     |
| Online change that deletes a variable | The same, for this variable                        | Stop using it                                      |
| Online change that changes its type   | **You may get wrong values without an error**      | Call `invalidate_symbol_cache` and subscribe again |

To notice online changes, use the `subscribe_online_change_count` method.

## Using the TwinCAT System Logger

`AdsLogger` reads and writes the messages in the TwinCAT system log, you can see them in your XAE's error list:

```rust,no_run
use std::time::Duration;
use tcads_client::core::LogMessageType;
use tcads_client::devices::blocking::AdsLogger;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let logger = AdsLogger::connect_local(Duration::from_secs(5))?;
    let (entries, _) = logger.subscribe()?;

    logger.write_log(LogMessageType::HINT, "MyApp", "Started")?;

    let entry = entries.recv()?;
    println!("{}: {}", entry.value().sender(), entry.value().message()); // MyApp: Started

    Ok(())
}
```

For messages and alarms of the TwinCAT 3 EventLogger, use `AdsEventLogger`.

## Accessing the system

`AdsSystemService` works with the computer that TwinCAT runs on. It reads and writes files, starts programs, and changes routes and the registry:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsSystemService;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let system = AdsSystemService::connect_local(Duration::from_secs(5))?;

    println!("Host name: {}", system.get_host_name()?);
    println!("TwinCAT version: {}", system.get_product_version()?);

    for route in system.get_routes()? {
        println!("Route: {} {}", route.name(), route.net_id());
    }

    Ok(())
}
```

## Finding ADS ports

`AdsRouter` lists the devices that are registered at a router:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRouter;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let router = AdsRouter::connect_local(Duration::from_secs(5))?;

    for port in router.get_ports()? {
        println!("{} {}", port.port(), port.name()); // 851 Port_851
    }

    Ok(())
}
```

## More clients

| Client              | AMS port                       | Access to                            |
|---------------------|--------------------------------|--------------------------------------|
| `AdsLicense`        | 30                             | Installed licenses and system ID     |
| `AdsRealtime`       | 200                            | CPU settings, load and latency       |
| `AdsTask`           | Port of the task, such as 350  | CPU time and cycle time of a task    |
| `AdsIo`             | 300                            | Devices of the I/O configuration     |
| `AdsEtherCatMaster` | 65535                          | EtherCAT states and slaves           |
| `AdsCoe`            | EtherCAT address of the device | CoE parameters of an EtherCAT device |
| `AdsAmsLogger`      | 10502                          | Captures of ADS traffic              |

## Talking to any ADS device

For servers without a client in this crate, use `AdsDevice`. It has the ADS commands, such as `read_device_info`, `read_state`, `write_control`, `read`, `write`, `add_notification` and more:

```rust,no_run
use std::time::Duration;
use tcads_client::core::AmsAddr;
use tcads_client::devices::blocking::AdsDevice;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let device = AdsDevice::connect(Duration::from_secs(5))?;
    let server = AmsAddr::from_local(851);

    let (version, name) = device.read_device_info(server)?;
    let (state, _) = device.read_state(server)?;

    println!("{name} {version}: {state:?}");

    Ok(())
}
```

### Sharing a connection

One device can talk to several servers at the same time. Clone it for each client:

```rust,no_run
use std::time::Duration;
use tcads_client::core::{AmsAddr, AmsNetId};
use tcads_client::devices::blocking::{AdsDevice, AdsLogger, AdsRuntime};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let device = AdsDevice::connect(Duration::from_secs(5))?;

    let plc = AdsRuntime::new(device.clone(), AmsAddr::from_local(851));
    let logger = AdsLogger::new(device.clone(), AmsNetId::local());

    Ok(())
}
```

You can also use the clones in several threads. Each request has an invoke ID that the response repeats, so every caller gets its own answer.

### Adding missing features

If a client lacks a feature, add it with `AdsDeviceExt`. This trait gives every client the ADS commands for its server. Here, `AdsRealtime` gets a method that reads the CPU limit of the real-time core:

```rust,no_run
use std::error::Error;
use std::time::Duration;
use tcads_client::core::{IndexGroup, IndexOffset};
use tcads_client::devices::blocking::{AdsDeviceExt, AdsRealtime};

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

    println!("Limit: {} %", realtime.get_load_limit()?);

    Ok(())
}
```

## Important notes

- **Always set a timeout.** `None` waits forever.
- **A write that timed out may still have happened.** ADS can't cancel a request, so read the value back
  before you repeat it.
- **Clients don't reconnect by themselves.** [Example 31][reconnect] shows how to do it.
- **You can miss notifications** if you read them too slowly. A subscription holds 10,000 of them, then
  drops the oldest. `missed` tells you how many, and `set_limit` changes the number.
- **`AdsIo` and `AdsEtherCatMaster` were only tested in simulation**, and `AdsCoe` was not tested with an
  EtherCAT slave.
- **The API can change** until version 1.0.

## Further reading

- [More examples][examples], with a TwinCAT project to run them against
- Guides: [connect without a local router][routes], and [connect over Unix domain sockets][uds] on
  Beckhoff RT Linux and TwinCAT/BSD
- [`tcads-serde`][serde], for the PLC types and their Rust types
- [`tcads-server`](https://docs.rs/tcads-server), for devices that act as servers
- Beckhoff's [introduction to ADS][ads]

[examples]: https://github.com/fisothemes/tcads-rs/tree/master/examples
[reconnect]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/31_app_reconnect.rs
[routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
[uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
[serde]: https://docs.rs/tcads-serde
[ads]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html
[specification]: https://infosys.beckhoff.com/english.php?content=../content/1033/tc3_grundlagen/116159883.html&id=4295072484284507589
