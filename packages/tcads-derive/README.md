[![Crates.io](https://img.shields.io/crates/v/tcads-derive.svg)](https://crates.io/crates/tcads-derive)
[![Documentation](https://docs.rs/tcads-derive/badge.svg)](https://docs.rs/tcads-derive)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/fisothemes/tcads-rs/blob/master/LICENSE)

# TwinCAT ADS Derive Macros

This crate has the macros for [`tcads`](https://docs.rs/tcads) that describe PLC types, for a test or for your
own server:

| Macro         | What it does                                                            |
|---------------|-------------------------------------------------------------------------|
| `AdsType`     | Turns a Rust struct or enum into a PLC type                             |
| `ads_methods` | Describes the functions of an `impl` block as PLC methods               |

## Installation

If you use `tcads`, turn on its feature `derive`. The macros are then in `tcads::derive`:

```toml
[dependencies]
tcads = { version = "0.3.0-alpha.1", features = ["derive"] }
```

If you use the smaller crates, add this one next to `tcads-core`:

```toml
[dependencies]
tcads-core = "0.3.0-alpha.1"
tcads-derive = "0.3.0-alpha.1"
```

## Example

```rust
use tcads_core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
use tcads_derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    speed: f64,
    #[ads_type(as = WORD)]
    status: u16,
}

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let motor = types.add::<Motor>()?;

    assert_eq!(motor.name(), "ST_Motor");
    assert_eq!(motor.size(), 16);
    assert_eq!(motor.field_infos()[1].type_name(), "WORD");
    Ok(())
}
```

`motor` is an `AdsTypeInfo`, as you would get it from a PLC. A `u16` is a `UINT`, unless you name another
type with `as`. The [documentation of the macro](https://docs.rs/tcads-derive/latest/tcads_derive/derive.AdsType.html)
lists all options. [`ads_methods`](https://docs.rs/tcads-derive/latest/tcads_derive/attr.ads_methods.html) has an
example with a method.

## License

MIT
