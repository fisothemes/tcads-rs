[![Crates.io](https://img.shields.io/crates/v/tcads-serde.svg)](https://crates.io/crates/tcads-serde)
[![Documentation](https://docs.rs/tcads-serde/badge.svg)](https://docs.rs/tcads-serde)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS Serde

This crate converts bytes from the PLC to Rust types and back, using [`serde`](https://serde.rs). It
handles the offsets, padding, strings and nested types for you.

It works with any ADS library that can read and write bytes, including your own. If you use
[`tcads-client`](https://docs.rs/tcads-client), `read_value` and `write_value` already do this for you.

## Installation

```toml
[dependencies]
tcads-serde = "0.3.0-alpha.1"
serde = { version = "1", features = ["derive"] }
```

The types from [`tcads-core`](https://docs.rs/tcads-core) are included as `tcads_serde::core`. This crate is
also part of [`tcads`](https://docs.rs/tcads), as `tcads::serde`.

## Using your own types

This function block holds a recipe:

```iecst
TYPE ST_RecipeStep :
STRUCT
    eCommand  : E_RecipeStepCommand;
    fTarget   : LREAL;
    tDuration : TIME;
END_STRUCT
END_TYPE

FUNCTION_BLOCK FB_Recipe
VAR
    Id      : STRING(20);
    arSteps : ARRAY[0..4] OF ST_RecipeStep;
END_VAR
```

Write the same types in Rust:

```rust
use serde::{Deserialize, Serialize};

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
    target: f64,
    duration_ms: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct Recipe {
    id: String,
    steps: Vec<Step>,
}
```

Then convert the bytes that you read from the PLC:

```rust,ignore
let mut recipe: Recipe = from_bytes(bytes, recipe_type, types)?;
```

- **Structs** need the same number of fields as in the PLC, in the same order. The names can differ. Leave
  out static variables and properties, because they are not part of the value.
- **Enums** need the same variant names as in the PLC. See [Enums](#enums) for more.
- **Extra fields** that the PLC doesn't have need `#[serde(skip)]`.

## Getting the types from the PLC

The PLC can describe all of its types. Get the descriptions with two ADS reads:

| Index group | Index offset | Length    | Result                                              |
|-------------|--------------|-----------|-----------------------------------------------------|
| `0xF00F`    | `0`          | `64`      | The size of the descriptions, as a `u32` at byte 12 |
| `0xF00E`    | `0`          | That size | The descriptions                                    |

Put them in an `AdsTypeCache`:

```rust
use tcads_serde::AdsTypeCache;
use tcads_serde::core::{AdsSymbolUploadInfo, AdsTypeInfo, AdsTypeInfoIteratorOwned};

/// `info` is what the PLC returns for index group `0xF00F`, and `descriptions` for `0xF00E`.
fn load_types(
    info: &[u8],
    descriptions: Vec<u8>,
) -> Result<AdsTypeCache, Box<dyn std::error::Error>> {
    // Has the encoding of names and comments, and the pointer size
    let info = AdsSymbolUploadInfo::try_from_slice(info)?;
    let types: Vec<AdsTypeInfo> =
        AdsTypeInfoIteratorOwned::new(descriptions, info.text_encoding())
            .collect::<Result<_, _>>()?;

    let mut cache = AdsTypeCache::new(info.platform_ptr_size().unwrap_or(8));
    cache.insert_all(types);
    Ok(cache)
}
```

`get_type_info` finds a type by its name, such as `FB_Recipe`. Load the types again when the PLC program
changes. To store them in another way, implement the `TypeProvider` trait.

## Changing a value

This function changes one field of a recipe step. `bytes` is the value that you read from the PLC:

```rust
use serde::{Deserialize, Serialize};
use tcads_serde::{AdsTypeCache, TypeProvider, from_bytes, to_bytes};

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
    target: f64,
    duration_ms: u32,
}

fn set_target(
    bytes: &mut [u8],
    types: &AdsTypeCache,
    target: f64,
) -> Result<(), Box<dyn std::error::Error>> {
    let step_type = types.get_type_info("ST_RecipeStep").ok_or("unknown type")?;

    let mut step: Step = from_bytes(bytes, step_type, types)?;
    step.target = target;
    to_bytes(&step, bytes, step_type, types)?;

    Ok(())
}
```

Then write `bytes` back to the PLC.

`to_vec` returns new bytes instead. **Don't use it for function blocks**, or for types that contain them.
A function block also stores pointers that the PLC needs, and `to_vec` replaces them with zeros. `to_bytes`
keeps them, as long as you give it the bytes that you read.

## Types

| PLC type                                  | Rust type                             |
|-------------------------------------------|---------------------------------------|
| `BOOL`, `BIT`                             | `bool`                                |
| `INT`, `UDINT`, `LREAL` and other numbers | Any number type                       |
| `BYTE`, `WORD`, `DWORD`, `LWORD`          | Any number type                       |
| `TIME`                                    | A number, in milliseconds             |
| `DT`                                      | A number, in seconds since 1970       |
| `STRING`, `WSTRING`                       | `String`                              |
| `ARRAY`                                   | `Vec<T>` or `[T; N]`                  |
| `ARRAY` with several dimensions           | `Vec<Vec<T>>` or `[[T; N]; M]`        |
| `STRUCT`, `FUNCTION_BLOCK`                | A struct or a tuple                   |
| Enum                                      | An enum or a number                   |
| Alias                                     | The same as for the type it refers to |

Numbers are converted for you, if the value stays exactly the same. For example, you can write `1u32` to a
`DINT` or a `REAL`, but writing `-1` to a `UDINT` or `1.5` to a `DINT` gives an error. The one exception is
an `f64` that you write to a `REAL`, which is rounded.

## Enums

Enums are matched by name, not by number. This Rust enum has only some of the PLC's names, and one of its
own:

```iecst
TYPE E_RecipeStepCommand :
(
    Idle := 0,
    Heat,
    Cool,
    Mix,
    Pump
) BYTE;
END_TYPE
```

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
enum Command {
    #[serde(rename = "Idle")] // The name in the PLC
    Off,
    Heat,
    Cool,
    #[serde(other)] // All other names
    Other,
}
```

| Value in the PLC | As `Command` | As a number | As a `Value`   |
|------------------|--------------|-------------|----------------|
| `Idle`           | `Off`        | `0`         | `Enum("Idle")` |
| `Heat`           | `Heat`       | `1`         | `Enum("Heat")` |
| `Mix`            | `Other`      | `3`         | `Enum("Mix")`  |
| `99`             | Error        | `99`        | A number, `99` |

- **Names that your enum doesn't have** give an error, unless it has a variant with `#[serde(other)]`. You
  can't write that variant, because the PLC doesn't know its name.
- **A PLC variable can hold a number without a name**, such as `99` here. If that can happen, read it as a
  number or a `Value`.
- **Numbers in your Rust enum are ignored**, such as `Running = 99`. The PLC's numbers are always used.
- **To match by number instead**, use the [`serde_repr`](https://docs.rs/serde_repr) crate.
- **Variants can't contain data**, such as `Heat(f64)`, because PLC enums are only numbers.

## Calling methods

A method has a list of inputs and outputs instead of one type. This one has two inputs and two outputs:

```iecst
{attribute 'TcRpcEnable'}
METHOD DivideValues : DINT
VAR_INPUT
    nNumerator, nDenominator : DINT;
END_VAR
VAR_OUTPUT
    nRemainder : DINT;
END_VAR
```

`to_rpc_fields` converts the inputs, and `from_rpc_fields` converts the outputs:

```rust
use std::rc::Rc;
use tcads_serde::resolvers::{ResolvedField, resolve_indirection};
use tcads_serde::{
    AdsTypeCache, Error, Result, TypeProvider, from_rpc_fields, to_rpc_fields,
};

/// Finds the type and position of each input or output.
fn fields<'a>(names: &[&str], types: &'a AdsTypeCache) -> Result<Rc<[ResolvedField<'a>]>> {
    let mut offset = 0;
    names
        .iter()
        .map(|&name| {
            let type_info = types
                .get_type_info(name)
                .ok_or_else(|| Error::TypeNotFound(name.into()))?;
            let type_info = resolve_indirection(type_info, types, types.get_platform_ptr_size())?;

            let field = ResolvedField::new(offset, type_info.size(), type_info);
            offset += type_info.size();
            Ok(field)
        })
        .collect()
}

fn divide_inputs(numerator: i32, denominator: i32, types: &AdsTypeCache) -> Result<Vec<u8>> {
    let mut bytes = vec![0; 8]; // Two DINTs
    let inputs = fields(&["DINT", "DINT"], types)?;

    to_rpc_fields((numerator, denominator), &mut bytes, inputs, types)?;
    Ok(bytes)
}

fn divide_outputs(bytes: &[u8], types: &AdsTypeCache) -> Result<(i32, i32)> {
    let outputs = fields(&["DINT", "DINT"], types)?;

    from_rpc_fields(bytes, outputs, types)
}
```

- **Inputs** are the `VAR_INPUT` and `VAR_IN_OUT` variables, in the order they are declared.
- **Outputs** start with the return value, if there is one, followed by the `VAR_OUTPUT` and `VAR_IN_OUT`
  variables in the order they are declared.
- **Several values** are a tuple, an array or a struct. Only the order counts, not the names.
- **One value** is a tuple with one element, such as `(100,)`.
- **No values** are `()`.

To call the method, send two ADS ReadWrite requests:

| Index group | Index offset | Data to write              | Result                 |
|-------------|--------------|----------------------------|------------------------|
| `0xF003`    | `0`          | `MAIN.fbMath#DivideValues` | The handle, as a `u32` |
| `0xF005`    | The handle   | The inputs                 | The outputs            |

With `tcads-client`, this is one call:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let (quotient, remainder): (i32, i32) =
        plc.rpc("MAIN.fbMath", "DivideValues", (100, 3))?;
    println!("{quotient}, {remainder}"); // 33, 1

    Ok(())
}
```

`rpc` finds the types of the inputs and outputs for you. It takes one value directly, such as `100` instead
of `(100,)`.

## Reading without a Rust type

`Value` can hold any PLC value, and keeps the names from the PLC. This function returns any variable as
JSON, with the `serde_json` crate:

```rust
use tcads_serde::{AdsTypeCache, TypeProvider, Value, from_bytes};

fn to_json(
    bytes: &[u8],
    type_name: &str,
    types: &AdsTypeCache,
) -> Result<String, Box<dyn std::error::Error>> {
    let type_info = types.get_type_info(type_name).ok_or("unknown type")?;
    let value: Value = from_bytes(bytes, type_info, types)?;

    Ok(serde_json::to_string_pretty(&value)?)
}
```

Use the names to get a part of it, such as `value["arSteps"][0]["fTarget"]`. This panics if the name
doesn't exist, and `get` returns `None` instead. You can also change a `Value` and convert it back with
`to_bytes`.

## Using it with `tcads-client`

`AdsRuntime` gets the types, reads the bytes and converts them:

```rust,no_run
use std::time::Duration;
use tcads_client::devices::blocking::AdsRuntime;
use tcads_serde::Value;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plc = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    let mut recipe: Value = plc.read_value("MAIN.fbCurrentRecipe")?;
    recipe["Id"] = "BATCH_ID_02".into();
    plc.write_value("MAIN.fbCurrentRecipe", &recipe)?;

    Ok(())
}
```

`write_value` keeps the pointers of function blocks.

## Important notes

- **You can't write `None`**, because the PLC has no empty value.
- **A `STRING` can only hold Windows-1252 characters**, such as `ä` or `€`. Others, such as `日`, give an
  error. Use a `WSTRING` for them, or mark the `STRING` as UTF-8 in the PLC code:

  ```text
  {attribute 'TcEncoding' := 'UTF-8'}
  sName : STRING(80);
  ```

  Fields of a struct are then converted correctly. For a single `STRING`, use `from_bytes_with` and
  `to_bytes_with`, because its type does not say that it is UTF-8. The clients in `tcads-client` do this for
  you.
- **The API can change** until version 1.0.

## Further reading

- [Example 17][example], a recipe that is converted and written to the PLC
- [`tcads-client`](https://docs.rs/tcads-client), to read and write PLC variables
- [`tcads-core`](https://docs.rs/tcads-core), for the type descriptions and the other structures of
  the protocol
- The [`serde` documentation](https://serde.rs), for its attributes

[example]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/17_rtime_serde.rs
