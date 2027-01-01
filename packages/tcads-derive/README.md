[![Crates.io](https://img.shields.io/crates/v/tcads-derive.svg)](https://crates.io/crates/tcads-derive)
[![Documentation](https://docs.rs/tcads-derive/badge.svg)](https://docs.rs/tcads-derive)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS Derive

This crate contains the procedural macros for the `tcads` crates. They write code for you that would otherwise be
long or repetitive.

Currently, it has these macros:

| Macro           | Use it on        | Creates                                            |
|-----------------|------------------|----------------------------------------------------|
| [`AdsType`]     | A struct or enum | The description of a PLC type                      |
| [`ads_methods`] | An `impl` block  | The description of the methods of a function block |

## Installation

```toml
[dependencies]
tcads-core = "0.3.0-alpha.1"
tcads-derive = "0.3.0-alpha.1"
```

[`tcads-core`](https://docs.rs/tcads-core) is needed because the macros create code that uses it.

This crate is also part of [`tcads`](https://docs.rs/tcads), as `tcads::derive`. There, it needs the feature
`derive`, and you don't have to add `tcads-core`.

## Describing PLC types

A description has the name, size and fields of a PLC type. Use it to test without a PLC, or to write a server with
PLC variables. `AdsType` creates it from a struct or an enum:

```rust
use tcads_core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
use tcads_derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    #[ads_type(name = "fSpeed")]
    speed: f64,
    #[ads_type(name = "nStatus", as = WORD)]
    status: u16,
}

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let motor = types.add::<Motor>()?;

    for field in motor.field_infos() {
        println!("{}: {}", field.name(), field.type_name());
    }

    Ok(())
}
```

It prints:

```text
fSpeed: LREAL
nStatus: WORD
```

By default, a `u16` is a `UINT`. `as` chooses another PLC type.

### Describing methods

`ads_methods` describes the functions of an `impl` block as methods that clients can call:

```rust
use tcads_derive::{AdsType, ads_methods};

#[derive(AdsType)]
#[ads_type(name = "FB_Math", function_block, methods)]
struct Math;

#[ads_methods]
impl Math {
    #[ads_type(name = "AddValues")]
    fn add_values(#[ads_type(name = "nA")] a: i32, #[ads_type(name = "nB")] b: i32) -> i32 {
        a + b
    }
}
```

It only describes the methods. Your server has to answer the calls itself.

The guide [Creating PLC types and variables][guide] shows how to use both macros, from a first type to a server.

## Important notes

- **The macros check your code while compiling.** For example, a `u32` for a `WORD` is an error.
- **The API can change** until version 1.0.

## Further reading

- [`tcads-core`](https://docs.rs/tcads-core), to describe types without macros
- [`tcads-serde`](https://docs.rs/tcads-serde), to turn Rust values into the bytes of a PLC, and back
- [`tcads-server`](https://docs.rs/tcads-server), to write a server

[`AdsType`]: https://docs.rs/tcads-derive/latest/tcads_derive/derive.AdsType.html
[`ads_methods`]: https://docs.rs/tcads-derive/latest/tcads_derive/attr.ads_methods.html
[guide]: https://github.com/fisothemes/tcads-rs/blob/master/docs/creating-types.md
