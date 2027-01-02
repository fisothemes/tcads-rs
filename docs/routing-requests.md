# Routing ADS requests to functions

An `AdsDeviceRouter` answers the requests of ADS clients with async functions, one for each address. This guide
builds a server for an oven and shows what you can do in such a function. For a shorter start, see the
[`tcads-server` README](https://docs.rs/tcads-server).

It needs the feature `routing`, which includes `tokio`:

```toml
[dependencies]
tcads = { version = "0.3.0-alpha.1", features = ["derive", "routing"] }
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["full"] }
```

`derive` and [`serde`](https://docs.rs/serde) are only needed for [your own structs](#structs).

## A first route

This server has one value, the temperature of the oven:

```rust
use std::time::Duration;
use tcads::core::AdsDeviceVersion;
use tcads::server::devices::tokio::AdsDevice;
use tcads::server::routing::{AdsDeviceRouter, Data, read, serve};

const OVEN: u32 = 0x1000;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let router = AdsDeviceRouter::new()
        .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
        .route((OVEN, 0), read(temperature));

    let device = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
    serve(device, router).await?;
    Ok(())
}

async fn temperature() -> Data<f32> {
    Data(21.5)
}
```

`temperature` is a handler: an async function that answers a request. `route` connects it to an address, here the
index group `0x1000` and the index offset `0`. `Data` converts the value to the format of a PLC.

A client on the same computer reads the 4 bytes of the `REAL`:

```rust
use std::time::Duration;
use tcads::client::devices::blocking::AdsDevice;
use tcads::core::AmsAddr;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = AdsDevice::connect(Duration::from_secs(5))?;
    let oven = AmsAddr::new(client.get_local_net_id()?, 26777);

    let data = client.read(oven, 0x1000.into(), 0.into(), 4)?;
    println!("{}", f32::from_le_bytes(data.as_slice().try_into()?)); // 21.5

    Ok(())
}
```

The other examples in this guide only show the router and its handlers. `main` stays the same.

## Addresses

A route covers one index offset, a range of them, or a whole index group:

| Address                   | Covers                          |
|---------------------------|---------------------------------|
| `(0x1000, 4)`             | The index offset `4`            |
| `(0x1000, 0..100)`        | The index offsets `0` to `99`   |
| `IndexGroup::new(0x1000)` | All index offsets of this group |

With a range, one handler can answer for several values. `IndexOffset` as an argument says which one the client
wants. This oven has four sensors, at the index offsets `0` to `3`:

```rust
use tcads::core::{AdsDeviceVersion, IndexOffset};
use tcads::server::routing::{AdsDeviceRouter, Data, read};

const SENSORS: u32 = 0x1001;

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((SENSORS, 0..4), read(sensor));

async fn sensor(offset: IndexOffset) -> Data<f32> {
    let temperatures = [21.5, 22.0, 21.8, 35.1];
    Data(temperatures[offset.as_u32() as usize])
}
```

The offsets are just numbers here, not positions in memory. You choose their meaning.

Routes can cover the same offset, and the order in which you add them doesn't matter:

- **For the same operation, the more exact route answers.** One offset comes before a range, and a range before the
  whole group.
- **Different operations don't affect each other.** If a range has `read` and one offset in it only has `write`, the
  range still answers reads of that offset.

### Mistakes in the routes

`serve` checks the `AdsDeviceRouter` before it answers the first request. It returns an error if:

- `device_info` is missing, or the name has more than 16 characters
- two routes of the same kind have the same operation for an offset, such as `(0x1000, 0..10)` and `(0x1000, 5..20)`
- a range is empty
- the PLC type of a value can't be described, for example because two different structs have the same PLC name

## Reading and writing

A route can have a handler for each of these operations:

| Operation    | The client                      | The handler returns             |
|--------------|---------------------------------|---------------------------------|
| `read`       | reads a value                   | `Data<T>` or `RawData`          |
| `write`      | writes a value                  | nothing                         |
| `read_write` | sends a value and gets one back | `Data<T>` or `RawData`          |
| `subscribe`  | gets a value again and again    | see the [README][subscriptions] |

Start with one and add the others to it, such as `read(setpoint).write(set_setpoint)`. An operation without a
handler gives the client the error `AdsErrDeviceSrvNotSupp`.

To refuse a request, return a `Result` with an `AdsReturnCode`. This oven has baking programs. The client sends the
number of a program and gets its temperature:

```rust
use tcads::core::{AdsDeviceVersion, AdsReturnCode};
use tcads::server::routing::{AdsDeviceRouter, Data, read_write};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 20), read_write(program));

async fn program(Data(number): Data<u16>) -> Result<Data<f32>, AdsReturnCode> {
    match number {
        1 => Ok(Data(180.0)), // Cake
        2 => Ok(Data(250.0)), // Pizza
        _ => Err(AdsReturnCode::AdsErrDeviceNotFound),
    }
}
```

`Data` as an argument is what the client sent, and `Data` as the result is what it gets.

### Structs

For your own structs, derive `AdsType`, `Serialize` and `Deserialize`:

```rust
use serde::{Deserialize, Serialize};
use tcads::core::AdsDeviceVersion;
use tcads::derive::AdsType;
use tcads::server::routing::{AdsDeviceRouter, Data, read};

#[derive(AdsType, Serialize, Deserialize)]
#[ads_type(name = "ST_Status")]
struct Status {
    #[ads_type(name = "bHeating")]
    heating: bool,
    #[ads_type(name = "fTemperature")]
    temperature: f32,
    #[ads_type(name = "sProgram", string = 20)]
    program: String,
}

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 30), read(status));

async fn status() -> Data<Status> {
    Data(Status {
        heating: true,
        temperature: 21.5,
        program: "Pizza".into(),
    })
}
```

A PLC reads it into a struct with the same fields:

```iecst
TYPE ST_Status :
STRUCT
    bHeating     : BOOL;
    fTemperature : REAL;
    sProgram     : STRING(20);
END_STRUCT
END_TYPE
```

The fields are where a 64-bit PLC with TwinCAT 3.1.4026 has them. For another one, set it with `target`, for example
`.target(AdsTypeTarget::X86_4024)` for Windows CE. [Creating PLC types and variables](creating-types.md) explains the
options of `ads_type`.

### Bytes

`RawData` is for data without a PLC type, such as a file:

```rust
use tcads::core::{AdsDeviceVersion, AdsReturnCode};
use tcads::server::routing::{AdsDeviceRouter, RawData, read};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 40), read(recipe));

async fn recipe() -> Result<RawData, AdsReturnCode> {
    match tokio::fs::read("recipe.txt").await {
        Ok(bytes) => Ok(RawData(bytes)),
        Err(_) => Err(AdsReturnCode::AdsErrDeviceNotFound),
    }
}
```

### Sizes

The client says how many bytes it wants to read. The `AdsDeviceRouter` checks the sizes for you:

| The client                                    | It gets                         |
|-----------------------------------------------|---------------------------------|
| reads fewer bytes than the answer has         | `AdsErrDeviceInvalidSize`       |
| reads more bytes than the answer has          | The answer, without extra bytes |
| writes more or fewer bytes than `Data<T>` has | `AdsErrDeviceInvalidSize`       |
| writes bytes that are no valid `T`            | `AdsErrDeviceInvalidData`       |

With `RawData` as an argument, the handler gets any number of bytes and has to check them itself.

## Sharing state

`with_state` gives your handlers access to the values of your program. Put them into a struct that is `Clone`:

```rust
use tcads::core::{AdsDeviceVersion, AdsReturnCode};
use tcads::server::routing::{AdsDeviceRouter, Data, State, Variable, read, write};

#[derive(Clone)]
struct Oven {
    setpoint: Variable<f32>,
    heating: Variable<bool>,
}

let oven = Oven {
    setpoint: Variable::new(180.0),
    heating: Variable::new(false),
};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 4), read(setpoint).write(set_setpoint))
    .route((0x1000, 8), write(start))
    .with_state(oven.clone());

async fn setpoint(State(oven): State<Oven>) -> Data<f32> {
    Data(oven.setpoint.get())
}

async fn set_setpoint(
    State(oven): State<Oven>,
    Data(new): Data<f32>,
) -> Result<(), AdsReturnCode> {
    if !(0.0..=300.0).contains(&new) {
        return Err(AdsReturnCode::AdsErrDeviceInvalidData);
    }
    oven.setpoint.update(|setpoint| *setpoint = new);
    Ok(())
}

async fn start(State(oven): State<Oven>) {
    oven.heating.update(|heating| *heating = true);
}
```

Each handler gets a clone of the `Oven`. The clones share their values, because a clone of a `Variable` has the same
value. For a plain field such as `setpoint: f32`, each clone would have its own. Anything else that is shared works
too, such as an `Arc<Mutex<T>>`.

> [!WARNING]
> Don't use the same `Variable` inside its own `update`. This waits forever.

### Reacting to a change

`changes` returns the values that a `Variable` gets from now on, no matter who sets them:

```rust
use tcads::server::routing::Variable;

let setpoint = Variable::new(180.0_f32);

let mut changes = setpoint.changes();
tokio::spawn(async move {
    while let Some(new) = changes.next().await {
        println!("The new setpoint is {new}");
    }
});
```

If the value changes several times before you ask for the next one, you only get the newest.

### Requests at the same time

The requests of one client are handled one after the other, in the order in which they arrive, as on a PLC. The
requests of different clients are handled at the same time.

So two clients can change a value at the same time. Change it in one `update`, because nobody else can use the value
in the meantime:

```rust
use tcads::server::routing::Variable;

let count = Variable::new(0);

// Wrong: another client can change the count between these two lines
let old = count.get();
count.update(|count| *count = old + 1);

// Right
count.update(|count| *count += 1);
```

### Slow handlers

A slow handler holds up the other requests of the same client. If the order doesn't matter, add `concurrent` to the
route:

```rust
use std::time::Duration;
use tcads::core::AdsDeviceVersion;
use tcads::server::routing::{AdsDeviceRouter, Data, read};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 0), read(temperature))
    .route((0x1000, 50), read(weight).concurrent());

async fn temperature() -> Data<f32> {
    Data(21.5)
}

async fn weight() -> Data<f32> {
    tokio::time::sleep(Duration::from_secs(2)).await; // The scale needs 2 seconds
    Data(1.2)
}
```

A client can now read the temperature while it waits for the weight. Without `concurrent`, it gets the temperature
after 2 seconds.

- **`concurrent` counts for all operations of the route.** With a `write` handler, an older value can arrive after a
  newer one.
- **Several requests of one client can run the same handler at once**, so the same care is needed as with several
  clients.
- **The parts of a sum command are still handled one after the other.**

> [!IMPORTANT]
> Use the functions of Tokio to wait, such as `tokio::time::sleep`. `std::thread::sleep` and long calculations also
> hold up the requests of other clients. Move them to `tokio::task::spawn_blocking`.

## Arguments of a handler

A handler has up to 8 arguments, in any order. Each one is an extractor, which takes something out of the request:

| Argument                        | Contains                                               | Available for         |
|---------------------------------|--------------------------------------------------------|-----------------------|
| `Data<T>`                       | The value that the client sent                         | `write`, `read_write` |
| `RawData`                       | The bytes that the client sent                         | `write`, `read_write` |
| `State<S>`                      | A clone of what you passed to `with_state`             | everything            |
| `Client`                        | The AMS Net ID and port of the client                  | everything            |
| `IndexGroup`, `IndexOffset`     | The address that the client uses                       | all routes            |
| `AdsNotificationAttrib`         | The settings of a subscription, such as the cycle time | `subscribe`           |
| `Option<AdsNotificationAttrib>` | The same, or `None` for other operations               | everything            |

This handler logs who starts the oven:

```rust
use tcads::core::AdsDeviceVersion;
use tcads::server::routing::{AdsDeviceRouter, Client, Data, write};

let router: AdsDeviceRouter = AdsDeviceRouter::new()
    .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
    .route((0x1000, 8), write(start));

async fn start(Client(client): Client, Data(minutes): Data<u16>) {
    println!("{client} starts the oven for {minutes} minutes");
}
```

If an extractor can't get its value, the client gets an error and the handler isn't called. So `start` only runs if
the client sends exactly 2 bytes.

## Further reading

- [`tcads-server`](https://docs.rs/tcads-server), for subscriptions and layers
- [Example 50][50], a complete server with a client in the PLC
- [Creating PLC types and variables](creating-types.md)

[subscriptions]: https://docs.rs/tcads-server/latest/tcads_server/#subscriptions
[50]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/50_server_routing.rs
