# Creating PLC types and variables

ADS clients find out about types and variables from the descriptions that a PLC sends. You can create the same
descriptions from Rust types, for example to test without a PLC or to write a server with its own variables.

The macros need the feature `derive`:

```toml
[dependencies]
tcads = { version = "0.3.0-alpha.1", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
```

[`serde`](https://docs.rs/serde) is only needed if your program turns its own structs or enums into PLC bytes, see
[Turning values into bytes](#turning-values-into-bytes).

## Describing a type

Derive `AdsType` for a struct:

```rust
use tcads::derive::AdsType;

/// A motor of the conveyor
#[derive(AdsType)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    #[ads_type(name = "bRunning")]
    running: bool,
    /// In mm/s
    #[ads_type(name = "fSpeed")]
    speed: f64,
    #[ads_type(name = "nStatus", as = WORD)]
    status: u16,
    #[ads_type(name = "sName", string = 20)]
    name: String,
    #[ads_type(name = "arLimits", bounds = 1..=3)]
    limits: [i32; 3],
}
```

It describes this PLC type:

```iecst
// A motor of the conveyor
TYPE ST_Motor :
STRUCT
    bRunning : BOOL;
    fSpeed   : LREAL; // In mm/s
    nStatus  : WORD;
    sName    : STRING(20);
    arLimits : ARRAY[1..3] OF DINT;
END_STRUCT
END_TYPE
```

Numbers and `bool` have a default PLC type, such as `LREAL` for `f64`. The options set what Rust can't express:

| Option           | Meaning                                                                   |
|------------------|---------------------------------------------------------------------------|
| `name = "..."`   | The name in the PLC. Without it, the Rust name is used                    |
| `as = WORD`      | The PLC type, if it isn't the default. You don't have to import `WORD`    |
| `string = 20`    | The length of a `STRING`. A `String` always needs it                      |
| `bounds = 1..=3` | The first and last index of an array. Without it, the array starts at `0` |

Comments with `///` become comments of the PLC type. Comments with `//` don't.

The [documentation of `AdsType`][derive] lists all options.

### Packing

TwinCAT leaves gaps between fields so that each one starts at a multiple of its size, up to 8 bytes. The pragma
`pack_mode` changes this limit, and `pack` is the option for it. With `1`, there are no gaps:

```rust
use tcads::derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "ST_Telegram", pack = 1, size = 11)]
struct Telegram {
    #[ads_type(name = "nId", as = BYTE)]
    id: u8,
    #[ads_type(name = "fValue")]
    value: f64,
    #[ads_type(name = "nChecksum", as = WORD)]
    checksum: u16,
}
```

```iecst
{attribute 'pack_mode' := '1'}
TYPE ST_Telegram :
STRUCT
    nId       : BYTE;
    fValue    : LREAL;
    nChecksum : WORD;
END_STRUCT
END_TYPE
```

| Field       | Byte with `pack = 1` | Byte without `pack` |
|-------------|----------------------|---------------------|
| `nId`       | 0                    | 0                   |
| `fValue`    | 1                    | 8                   |
| `nChecksum` | 9                    | 16                  |
| Total size  | 11                   | 24                  |

`size` is optional. It checks the size while compiling, so a mistake in the layout is an error.

### Enums

An enum needs a `repr`, which decides the PLC type of its values:

```rust
use tcads::derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "E_MotorState", attribute("qualified_only"))]
#[repr(i16)]
enum MotorState {
    Stopped = 0,
    Running = 1,
    /// Needs a reset
    Error = 100,
}
```

```iecst
{attribute 'qualified_only'}
TYPE E_MotorState :
(
    Stopped := 0,
    Running := 1,
    Error   := 100 // Needs a reset
) INT;
END_TYPE
```

### Function blocks and interfaces

An interface is a struct without fields. A function block names the interfaces that it implements:

```rust
use tcads::derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "I_Drive", interface)]
struct Drive;

#[derive(AdsType)]
#[ads_type(name = "FB_Drive", function_block, implements(Drive))]
struct DriveBlock {
    #[ads_type(name = "bEnabled")]
    enabled: bool,
    #[ads_type(name = "fPosition")]
    position: f64,
}
```

```iecst
FUNCTION_BLOCK FB_Drive IMPLEMENTS I_Drive
VAR
    bEnabled  : BOOL;
    fPosition : LREAL;
END_VAR
```

#### Object headers

A function block starts with an object header, which grows with each interface. It has one pointer that TwinCAT
always needs, and one more for each interface after `IMPLEMENTS`:

| Interfaces | Header on a 64-bit PLC | Header on a 32-bit PLC |
|------------|------------------------|------------------------|
| None       | 8 bytes                | 4 bytes                |
| 1          | 16 bytes               | 8 bytes                |
| 2          | 24 bytes               | 12 bytes               |
| 3          | 32 bytes               | 16 bytes               |

An interface that extends another one still counts as one. The header isn't in the list of fields, but `AdsType`
adds its size for you. In the example, `bEnabled` is therefore at byte 16 on a 64-bit PLC.

> [!WARNING]
> `tcads::serde::to_vec` fills the header with zeros. Never write these bytes to a function block in a PLC, because
> the PLC needs the pointers. Use `write_value` of `AdsRuntime`, which keeps them.

## Describing methods

Clients can call the methods of a function block if they have the pragma `{attribute 'TcRpcEnable'}`. To
describe such methods, put `#[ads_methods]` on an `impl` block, and add `methods` to the struct:

```rust
use tcads::derive::{AdsType, ads_methods};

#[derive(AdsType)]
#[ads_type(name = "FB_Math", function_block, methods)]
struct Math;

#[ads_methods]
impl Math {
    /// Adds the values of a list
    #[ads_type(name = "SumValues")]
    fn sum_values(
        &self,
        #[ads_type(name = "nCount")] count: u32,
        #[ads_type(name = "pData", length_is = count)] data: &[i32],
    ) -> i32 {
        data.iter().take(count as usize).sum()
    }
}
```

It describes this method:

```iecst
// Adds the values of a list
{attribute 'TcRpcEnable'}
METHOD SumValues : DINT
VAR_INPUT
    nCount : UDINT;
    {attribute 'TcRpcLengthIs' := 'nCount'}
    pData : POINTER TO DINT;
END_VAR
```

The Rust type of a parameter decides its kind:

| Rust                                 | PLC                                                  |
|--------------------------------------|------------------------------------------------------|
| `a: i16`                             | `VAR_INPUT`                                          |
| `a: &mut i16`                        | `VAR_IN_OUT`                                         |
| `a: &mut i16` with `out`             | `VAR_OUTPUT`                                         |
| `a: &[i32]` with `length_is = count` | A list, as a pointer with the pragma `TcRpcLengthIs` |

`length_is` names the parameter that has the length of the list. That parameter must come before the list.

An array in `VAR_IN_OUT` needs a type with a name, such as `T_Row`. Without one, a PLC wants an address, and
so does the description.

Every function in the block becomes a method. To leave one out, use `#[ads_type(skip)]` or put it in another
`impl` block. The [documentation of `ads_methods`][ads_methods] lists all options.

> [!IMPORTANT]
> `#[ads_methods]` only describes the methods. Your server has to answer the calls itself.

## Collecting the types

An `AdsTypeSet` holds the descriptions for one kind of PLC:

```rust
use tcads::core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);

    // A Rust type, such as `i32` or your own `Motor`
    let list = types.add::<[i16; 4]>()?;
    println!("{}: {} bytes", list.name(), list.size()); // ARRAY [0..3] OF INT: 8 bytes

    // A PLC type by its name
    types.add_named("ARRAY [1..3] OF STRING(20)")?;

    // A type that is only known while the program runs
    types.add_with("ST_Recipe", |f| {
        f.structure()
            .field::<f64>("fTarget")
            .field_named("nFlags", "WORD")
            .finish()
    })?;

    Ok(())
}
```

`AdsTypeTarget` has the pointer size and the TwinCAT version of the PLC, because both change the descriptions.
`X64_4026` is TwinCAT 3.1.4026 with 8-byte pointers.

Each call returns the description as an `AdsTypeInfo`. It also adds the types that the new type contains. If it
fails, the set doesn't change.

> [!TIP]
> Your types can also contain types from a PLC. Read `IndexGroup::DATA_TYPE_UPLOAD` from the PLC, and pass the
> answer to `import`.

## Turning values into bytes

A PLC stores a struct as bytes, with gaps between some fields. `tcads::serde` creates the same bytes from a Rust
value, and reads them back. It uses `serde`, so your type also derives `Serialize` and `Deserialize`:

```rust
use serde::{Deserialize, Serialize};
use tcads::core::{AdsTypeSet, AdsTypeTarget};
use tcads::derive::AdsType;
use tcads::serde::{AdsTypeCache, TypeProvider};

#[derive(AdsType, Serialize, Deserialize)]
#[ads_type(name = "ST_Limit")]
struct Limit {
    #[ads_type(name = "bEnabled")]
    enabled: bool,
    #[ads_type(name = "nMax")]
    max: i32,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    types.add::<Limit>()?;

    // `tcads::serde` looks up the types here
    let mut cache = AdsTypeCache::new(types.target().pointer_size());
    cache.insert_all(types);
    let info = cache.get_type_info("ST_Limit").ok_or("type not found")?;

    let limit = Limit { enabled: true, max: 5 };
    let bytes = tcads::serde::to_vec(&limit, info, &cache)?;
    println!("{bytes:?}"); // [1, 0, 0, 0, 5, 0, 0, 0]

    let limit: Limit = tcads::serde::from_bytes(&bytes, info, &cache)?;
    println!("{}", limit.max); // 5

    Ok(())
}
```

[Example 47][47] does this with more types.

### Matching names

`AdsType` ignores the attributes of `serde`, such as `#[serde(rename = "...")]`.

- **Struct fields** are matched by their order, so their names can differ.
- **Enum variants** are matched by name. If you rename one, do it for both:

  ```rust
  use serde::{Deserialize, Serialize};
  use tcads::derive::AdsType;

  #[derive(AdsType, Serialize, Deserialize)]
  #[ads_type(name = "E_Direction")]
  #[repr(i16)]
  enum Direction {
      #[ads_type(name = "eLeft")]
      #[serde(rename = "eLeft")]
      Left,
      #[ads_type(name = "eRight")]
      #[serde(rename = "eRight")]
      Right,
  }
  ```

- **Skipped fields** with `#[ads_type(skip)]` also need `#[serde(skip)]`.

## Serving variables

An `AdsSymbolSet` holds the descriptions of variables. It gives each variable a place in one block of memory,
which your server creates:

```rust
use tcads::core::{AdsDescribeError, AdsSymbolSet, AdsTypeSet, AdsTypeTarget};
use tcads::derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    #[ads_type(name = "bRunning")]
    running: bool,
    #[ads_type(name = "fSpeed")]
    speed: f64,
}

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let mut symbols = AdsSymbolSet::new();
    symbols.add::<i32>(&mut types, "MAIN.nCount")?;
    symbols.add::<Motor>(&mut types, "MAIN.stMotor")?;
    symbols.add_named(&mut types, "MAIN.arMotors", "ARRAY [1..2] OF ST_Motor")?;

    let mut memory = vec![0; symbols.memory_size()];
    memory[..4].copy_from_slice(&5i32.to_le_bytes()); // MAIN.nCount := 5

    for name in ["MAIN.stMotor", "MAIN.stMotor.fSpeed", "MAIN.arMotors[2].fSpeed"] {
        if let Some(symbol) = symbols.find(&types, name) {
            let offset = symbol.index_offset().as_u32();
            println!("{name}: {} at byte {offset}", symbol.type_name());
        }
    }

    Ok(())
}
```

It prints:

```text
MAIN.stMotor: ST_Motor at byte 8
MAIN.stMotor.fSpeed: LREAL at byte 16
MAIN.arMotors[2].fSpeed: LREAL at byte 48
```

You only add whole variables. `find` also finds their fields and array elements, because clients can ask for any
part of a variable.

Your server answers the requests. These are the ones that clients use to find variables:

| Index group                             | Answer                                                |
|-----------------------------------------|-------------------------------------------------------|
| `IndexGroup::SYMBOL_UPLOAD_INFO2`       | `symbols.upload_info(&types).to_bytes()`              |
| `IndexGroup::SYMBOL_UPLOAD`             | `symbols.to_vec(encoding)`                            |
| `IndexGroup::DATA_TYPE_UPLOAD`          | `types.to_vec()`                                      |
| `IndexGroup::SYMBOL_INFO_BY_NAME_EX`    | `symbols.find(&types, name)`, then `to_vec(encoding)` |
| `IndexGroup::DATA_TYPE_INFO_BY_NAME_EX` | `types.get(name)`, then `to_vec(encoding)`            |

`encoding` is `types.target().encoding()`. TwinCAT 3.1.4026 sends names and comments as UTF-8, and 3.1.4024 as
Windows-1252.

[Example 48][48] is a complete server that also reads and writes the values.

## Loading a PLC project

TwinCAT writes a `.tmc` file into the folder of a PLC project each time you build it. It has the types and variables
of the program. Load it to write a server that stands in for the PLC. This needs the feature `tmc`:

```toml
[dependencies]
tcads = { version = "0.3.0-alpha.1", features = ["tmc"] }
```

```rust
use tcads::core::{AdsSymbolSet, AdsTmcFile, AdsTypeSet, AdsTypeTarget};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string("TestPlc.tmc")?;
    let file = AdsTmcFile::parse(&text)?;

    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let mut symbols = AdsSymbolSet::new();
    file.add_symbols(&mut types, &mut symbols)?;

    for symbol in symbols.iter() {
        println!("{}: {}", symbol.name(), symbol.type_name());
    }
    Ok(())
}
```

The file doesn't say which version of TwinCAT it is for, so you choose it. If the PLC has another pointer size than
the file, you get an error.

The variables keep the addresses of the PLC, which has several memory areas. Your server needs a buffer for each:

| Variables  | Index group                         |
|------------|-------------------------------------|
| `AT %I`    | `IndexGroup::IO_IMAGE_INPUT_BYTES`  |
| `AT %Q`    | `IndexGroup::IO_IMAGE_OUTPUT_BYTES` |
| `AT %M`    | `IndexGroup::PLC_MEMORY_BYTES`      |
| `RETAIN`   | `IndexGroup::PLC_RETAIN_BYTES`      |
| All others | `IndexGroup::PLC_DATA_BYTES`        |

A `BIT` has the next higher index group, such as `IndexGroup::PLC_MEMORY_BITS`, and its index offset is in bits.
`symbols.memory_size_of(area)` returns the size of a buffer. [Example 49][49] is a complete server.

> [!WARNING]
> The addresses are those of the last build. If you changed the program since, or the PLC runs an older one, its
> variables are in other places. A client should always ask the PLC.

Some types of TwinCAT itself, such as `OTCID`, aren't in the file. Clients then get their bytes, such as a `DWORD`.
To add their descriptions, load `TcBaseTypes.tmc` from your TwinCAT installation too:

```rust
let file = AdsTmcFile::parse(&project)?.with_shared_types(AdsTmcFile::parse(&base)?);
```

Start values are not loaded.

## Important notes

- **Your own types have a different GUID than in TwinCAT.** TwinCAT gives every type a GUID, and how it creates
  them for structs, enums and function blocks isn't documented. Yours only changes when the type changes. To
  use the one from a PLC, set `guid = "..."`. Pointers to pointers have another one too in TwinCAT 3.1.4026.
- **Some fields and method parameters have a different GUID too:** pointers and references to pointers or arrays,
  and arrays of pointers.
- **TwinCAT 3.1.4024 doesn't send the attributes of methods and parameters**, so types for it don't have them.
- **`X64_4024` and `X86_4026` were not compared with a PLC.** `X64_4026` and `X86_4024` were.
- **Servers were only tested with `AdsRuntime` and Beckhoff's .NET library**, not with a PLC as the client.

## Further reading

- [GUIDs of PLC types](guid-rules.md), for the rules that TwinCAT follows
- [`tcads-derive`](https://docs.rs/tcads-derive), for all options of the macros
- [`tcads-core`](https://docs.rs/tcads-core), to describe types and methods without macros
- [`tcads-serde`](https://docs.rs/tcads-serde), to convert values
- [`tcads-server`](https://docs.rs/tcads-server), to answer requests

[derive]: https://docs.rs/tcads-derive/latest/tcads_derive/derive.AdsType.html
[ads_methods]: https://docs.rs/tcads-derive/latest/tcads_derive/attr.ads_methods.html
[47]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/47_derive_types.rs
[48]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/48_server_symbols.rs
[49]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/49_server_tmc.rs
