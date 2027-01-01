[![Crates.io](https://img.shields.io/crates/v/tcads-core.svg)](https://crates.io/crates/tcads-core)
[![Documentation](https://docs.rs/tcads-core/badge.svg)](https://docs.rs/tcads-core)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS Core

This crate contains the structures and definitions of the TwinCAT ADS protocol, such as frames, commands,
symbols, types and return codes. All of them can be parsed from bytes, and most can be converted back.

It has no I/O and doesn't depend on an async runtime, so you can use it in any ADS project, including an
existing one.

## Installation

```toml
[dependencies]
tcads-core = "0.3.0-alpha.1"
```

This crate is also part of [`tcads`](https://docs.rs/tcads), as `tcads::core`.

Addresses, states, return codes, symbols and types implement `Serialize` and `Deserialize` from
[`serde`](https://serde.rs), so you can store them, for example as JSON.

## AMS

AMS carries the data between devices. Everything that goes through an AMS router is an `AmsFrame`.

### Frames

A frame has a header, with a command and a length, and the data:

```rust
use tcads_core::{AmsCommand, AmsFrame};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let frame = AmsFrame::new(AmsCommand::PortConnect, [0, 0]);

    let bytes = frame.to_vec();
    assert_eq!(bytes, [0x00, 0x10, 2, 0, 0, 0, 0, 0]);

    let received = AmsFrame::try_from_slice(&bytes)?;
    assert_eq!(received, frame);

    Ok(())
}
```

To read a frame from a connection, read the 6 bytes of the `AmsTcpHeader` first. Its `length` says how many
bytes follow. [`tcads-io`](https://docs.rs/tcads-io) does this for you.

### Addresses

An `AmsAddr` identifies a device. It has an AMS Net ID and a port:

```rust
use tcads_core::{AmsAddr, AmsNetId};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc: AmsAddr = "192.168.1.120.1.1:851".parse()?;
    assert_eq!(plc, AmsAddr::new(AmsNetId::new(192, 168, 1, 120, 1, 1), 851));

    Ok(())
}
```

### Commands for the router

These requests go to the router itself. They are in the `protocol` module:

| Request                 | Response                 | What it does                               |
|-------------------------|--------------------------|--------------------------------------------|
| `PortConnectRequest`    | `PortConnectResponse`    | Registers a port, and gives you an address |
| `PortCloseRequest`      | None                     | Gives the port back                        |
| `GetLocalNetIdRequest`  | `GetLocalNetIdResponse`  | Asks for the router's AMS Net ID           |
| `GetRuntimeTypeRequest` | `GetRuntimeTypeResponse` | Asks which kind of TwinCAT system it is    |

The router also sends a `RouterNotification` when its state changes.

## ADS

ADS sits on top of AMS. The `protocol` module has a request and a response for each ADS command.

### Requests

This request reads 4 bytes from the PLC:

```rust
use tcads_core::protocol::AdsReadRequest;
use tcads_core::{AmsAddr, AmsFrame, IndexGroup, IndexOffset};

fn read_request(plc: AmsAddr, source: AmsAddr) -> AmsFrame {
    let request = AdsReadRequest::new(
        plc,
        source,
        1, // Invoke ID
        IndexGroup::new(0x4020),
        IndexOffset::new(0),
        4, // Number of bytes to read
    );

    request.into_frame()
}
```

You choose the invoke ID, and the response has the same one.

### Responses

Use `try_from` to get the response out of a frame:

```rust
use std::error::Error;
use tcads_core::protocol::AdsReadResponse;
use tcads_core::{AdsReturnCode, AmsFrame};

fn read_count(frame: &AmsFrame) -> Result<u32, Box<dyn Error>> {
    let response = AdsReadResponse::try_from(frame)?;

    if response.result() != AdsReturnCode::Ok {
        return Err(response.result().into());
    }

    Ok(u32::from_le_bytes(response.data().try_into()?))
}
```

A device can report an error in two places:

- **In the ADS header:** `try_from` returns it as `ProtocolError::HeaderError`. The router uses this too, if it
  can't deliver a request.
- **After the header:** `result` returns it. TwinCAT's own devices do this.

### Answering requests

Requests can be parsed and responses can be created too, so you can also write a server:

```rust
use tcads_core::protocol::{AdsReadRequest, AdsReadResponseOwned, ProtocolError};
use tcads_core::{AdsReturnCode, AmsFrame};

fn answer(frame: &AmsFrame) -> Result<AmsFrame, ProtocolError> {
    let request = AdsReadRequest::try_from(frame)?;
    let header = request.header();

    let response = AdsReadResponseOwned::new(
        *header.source(), // The response goes back to the sender
        *header.target(),
        header.invoke_id(),
        AdsReturnCode::Ok,
        99u32.to_le_bytes(),
    );

    Ok(response.into_frame())
}
```

### Borrowed and owned types

Types with data of any length exist twice:

| Type                   | Data                    | Use it to                     |
|------------------------|-------------------------|-------------------------------|
| `AdsReadResponse`      | Borrowed from the frame | Parse, without copying        |
| `AdsReadResponseOwned` | Its own                 | Create a response, or keep it |

`into_owned` turns the first one into the second one, and `as_view` does the opposite.

### Notifications

A device can send values by itself after an `AdsAddDeviceNotificationRequest`. One frame can have several
values:

```rust
use tcads_core::AmsFrame;
use tcads_core::protocol::{AdsDeviceNotification, ProtocolError};

fn print_values(frame: &AmsFrame) -> Result<(), ProtocolError> {
    let notification = AdsDeviceNotification::try_from(frame)?;

    for (timestamp, sample) in notification.iter_samples() {
        println!("{timestamp}: {:?} has {:?}", sample.handle(), sample.data());
    }

    Ok(())
}
```

The handle says which subscription a value belongs to. It's in the `AdsAddDeviceNotificationResponse`.

### Sum commands

A sum command has several reads, writes or subscriptions in one request. It's sent as an
`AdsReadWriteRequest`, and types such as `SumReadRequest` and `SumReadResponse` are for its data.

## Symbols and types

A PLC can describe its variables and its types:

| Type            | Describes                                                                 |
|-----------------|---------------------------------------------------------------------------|
| `AdsSymbolInfo` | A variable: its name, type, size and address                              |
| `AdsTypeInfo`   | A type: its name, size, fields, array dimensions, enum values and methods |

This function prints the fields of a type:

```rust
use std::error::Error;
use tcads_core::{AdsStringEncoding, AdsTypeInfoIterator};

/// `descriptions` is what the PLC returns for index group `0xF00E`.
fn print_fields(
    descriptions: &[u8],
    encoding: AdsStringEncoding,
    type_name: &str,
) -> Result<(), Box<dyn Error>> {
    for type_info in AdsTypeInfoIterator::new(descriptions, encoding) {
        let type_info = type_info?;

        if type_info.name() == type_name {
            for field in type_info.field_infos() {
                println!("{}: {} at byte {}", field.name(), field.type_name(), field.offset());
            }
        }
    }

    Ok(())
}
```

`encoding` is how the PLC sends names and comments: UTF-8 since TwinCAT 3.1.4026, and Windows-1252 before. To get
it, read an `AdsSymbolUploadInfo` from index group `0xF00F`, and call `text_encoding`.

For `ST_RecipeStep` from the [example project][examples], it prints:

```text
eCommand: E_RecipeStepCommand at byte 0
fTarget: LREAL at byte 8
tDuration: TIME at byte 16
```

[`tcads-serde`](https://docs.rs/tcads-serde) uses these descriptions to convert PLC values to Rust types.

### Creating your own

You can also create these descriptions, for example to test without a PLC or to write a server with its own
variables. `AdsTypeSet` holds types, and `AdsSymbolSet` holds variables:

```rust
use tcads_core::{AdsDescribeError, AdsSymbolSet, AdsTypeSet, AdsTypeTarget};

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    types.add_with("ST_Motor", |f| {
        f.structure()
            .field::<bool>("bRunning")
            .field::<f64>("fSpeed")
            .finish()
    })?;

    let mut symbols = AdsSymbolSet::new();
    symbols.add_named(&mut types, "MAIN.stMotor", "ST_Motor")?;

    let speed = symbols.find(&types, "MAIN.stMotor.fSpeed");
    assert!(speed.is_some());

    Ok(())
}
```

[`tcads-derive`](https://docs.rs/tcads-derive) creates them from Rust structs and enums. See the guide
[Creating PLC types and variables][types].

With the feature `tmc`, `AdsTmcFile` loads them from the `.tmc` file of a PLC project.

## Return codes

`AdsReturnCode` has the error codes of the AMS router, ADS and the real-time system, each with a
description:

```rust
use tcads_core::AdsReturnCode;

let code = AdsReturnCode::from([0x03, 0x07, 0, 0]);

assert_eq!(code, AdsReturnCode::AdsErrDeviceInvalidOffset);
assert_eq!(code.to_string(), "ADS: Invalid index offset (0x703)");
```

A code that isn't in the list is `Unknown`, with its number.

## Other values

| Type              | What it is                                                                |
|-------------------|---------------------------------------------------------------------------|
| `AdsState`        | The state of a device, such as `Run`, `Stop` or `Config`                  |
| `AdsString`       | A `STRING`. The size includes the end, so `STRING(80)` is `AdsString<81>` |
| `WindowsFileTime` | A timestamp, with a precision of 100 ns                                   |
| `Guid`            | An ID, for example of a type or an event                                  |

There are also structures for the services of TwinCAT:

| For                  | Such as                                                    |
|----------------------|------------------------------------------------------------|
| The AMS router       | `AdsRouterInfo`, `AdsPortInfo`, `AdsRouteInfo`             |
| The system           | `AdsSystemState`, `AdsProductVersion`, `AdsNetworkAdapter` |
| Files and registry   | `AdsFileEntry`, `AdsFileStatus`, `WinRegistryValue`        |
| Logs and events      | `LogEntry`, `AdsEvent`                                     |
| Licenses             | `AdsLicenseOnlineInfo`, `AdsLicenseCheck`                  |
| The real-time system | `AdsR0CpuSettings`, `AdsR0CpuLatency`, `AdsTaskAccount`    |
| I/O and EtherCAT     | `AdsIoDevice`, `AdsEtherCatState`, `AdsCoeObjectInfo`      |

## Important notes

- **Frames can have up to 64 MiB of data.** `AmsFrame::new` panics if there is more, and `try_new` returns
  `None`.
- **All numbers are little-endian**, so use `to_le_bytes` and `from_le_bytes` for your data.
- **The API can change** until version 1.0.

## Further reading

- [`tcads-io`](https://docs.rs/tcads-io), to send and receive the frames
- [`tcads-client`](https://docs.rs/tcads-client) and [`tcads-server`](https://docs.rs/tcads-server), for
  complete clients and servers
- [Examples][examples], with a TwinCAT project
- Beckhoff's [introduction to ADS][ads], [structure of an AMS/TCP frame][frame] and
  [list of return codes][codes]

[examples]: https://github.com/fisothemes/tcads-rs/tree/master/examples
[ads]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/index.html
[types]: https://github.com/fisothemes/tcads-rs/blob/master/docs/creating-types.md
[frame]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/115845259.html
[codes]: https://infosys.beckhoff.com/content/1033/tc3_ads_intro/374277003.html
