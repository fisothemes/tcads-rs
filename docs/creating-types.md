# Creating PLC types and variables

A PLC tells its clients which types and variables it has. With `AdsType`, your program can do the same. You
describe a type once, as a Rust struct, and use it for two things:

- **Tests:** turn Rust values into the bytes that a PLC has in its memory, without a PLC.
- **Servers:** write a server that looks like a PLC, so that any ADS client can list its variables and read
  them by name.

You need the feature `derive`:

```toml
[dependencies]
tcads = { version = "0.3.0-alpha.1", features = ["derive"] }
```

## Describe a type

```rust
use tcads::derive::AdsType;

/// A motor of the conveyor
#[derive(AdsType)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    running: bool,
    /// In mm/s
    speed: f64,
    #[ads_type(as = WORD)]
    status: u16,
    #[ads_type(string = 20)]
    name: String,
    #[ads_type(bounds = 1..=3)]
    limits: [i32; 3],
}
```

This is the same as this PLC code:

```text
// A motor of the conveyor
TYPE ST_Motor :
STRUCT
    running : BOOL;
    speed : LREAL; // In mm/s
    status : WORD;
    name : STRING(20);
    limits : ARRAY [1..3] OF DINT;
END_STRUCT
END_TYPE
```

Numbers have a PLC type by themselves, such as `LREAL` for `f64`. For anything else, say what you mean:

- **`as = WORD`:** Rust has only `u16`, but a PLC has `UINT` and `WORD`. Without `as`, it is a `UINT`. You do
  not have to import `WORD`.
- **`string = 20`:** a PLC reserves space for a text, so it needs a length.
- **`bounds = 1..=3`:** an array of Rust starts at 0. Without `bounds`, so does the one of the PLC.

A comment with `///` becomes a comment of the PLC type. Use `//` for a note that only Rust programmers should
see.

The [documentation of the macro][derive] lists all options, also for enums, unions, function blocks,
interfaces and pointers.

### Describe methods

A function block can have methods that a client calls (RPC). Put `#[ads_methods]` on the `impl` block that has
them, and add `methods` to the struct:

```rust
use tcads::derive::{AdsType, ads_methods};

#[derive(AdsType)]
#[ads_type(name = "FB_Calc", function_block, methods)]
struct Calculator {
    calls: u32,
}

#[ads_methods]
impl Calculator {
    /// Adds the numbers of a list
    #[ads_type(name = "SumDints")]
    fn sum(
        &mut self,
        #[ads_type(name = "nCount")] count: u32,
        #[ads_type(name = "pData", length_is = count)] data: &[i32],
        #[ads_type(name = "nLargest", out)] largest: &mut i32,
    ) -> i32 {
        self.calls += 1;
        let data = &data[..count as usize];
        *largest = data.iter().copied().max().unwrap_or_default();
        data.iter().sum()
    }
}
```

This is the same as this PLC code:

```text
// Adds the numbers of a list
{attribute 'TcRpcEnable'}
METHOD SumDints : DINT
VAR_INPUT
    nCount : UDINT;
    {attribute 'TcRpcLengthIs' := 'nCount'}
    pData : POINTER TO DINT;
END_VAR
VAR_OUTPUT
    nLargest : DINT;
END_VAR
```

- A plain parameter is a `VAR_INPUT`. `&mut` makes it a `VAR_IN_OUT`, and `&mut` with `out` a `VAR_OUTPUT`.
- **`length_is = count`:** a list can have any length, so the PLC needs another parameter with the number of
  values. It has to come before the list. TwinCAT ignores a mistake here, and the method then takes only one
  value. With the macro, your program does not compile.
- Every function in the block becomes a method. Use `#[ads_type(skip)]` for one that should not, or put it in
  another `impl` block.

The functions stay as they are, so you can still call them from Rust. The [documentation of
`ads_methods`][ads_methods] lists all options. For methods that you do not have as Rust functions, implement
`AdsMethods` by hand.

### Serde has its own names

`#[serde(rename = "...")]` does not change the PLC name, because serde names are often for another format, such
as JSON. If a field has another name in the PLC, and you want to convert values too, write it twice:

```rust
use tcads::derive::AdsType;
use tcads::serde::{Deserialize, Serialize};

#[derive(AdsType, Serialize, Deserialize)]
#[ads_type(name = "ST_Pump")]
struct Pump {
    #[ads_type(name = "fPressure")]
    #[serde(rename = "fPressure")]
    pressure: f64,
}
```

If the names are different, `tcads::serde` returns an error when it converts a value.

## Collect the types

An `AdsTypeSet` holds the types for one kind of PLC. `AdsTypeTarget` says which, because a pointer has 4 or 8
bytes, and TwinCAT 3.1.4026 describes some types in more detail than 4024:

```rust
use tcads::core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);

    // A type from Rust. `types.add::<Motor>()` works in the same way.
    let list = types.add::<[i16; 4]>()?;
    println!("{} has {} bytes", list.name(), list.size()); // ARRAY [0..3] OF INT has 8 bytes

    // A type by its PLC name
    types.add_named("ARRAY [1..3] OF STRING(20)")?;

    // A type that you only know when the program runs
    types.add_with("ST_Recipe", |f| {
        f.structure()
            .field::<f64>("fTarget")
            .field_named("nFlags", "WORD")
            .finish()
    })?;

    Ok(())
}
```

You get an `AdsTypeInfo`, like the one that `AdsRuntime` gets from a PLC. The set also adds every type that
yours needs. If something is wrong, you get an error and the set stays as it was.

To use the types of a real PLC in your own, pass the PLC's answer to `IndexGroup::DATA_TYPE_UPLOAD` to
`import`.

## Convert values without a PLC

Put the types into an `AdsTypeCache`. This is what `tcads::serde` uses to look up types:

```rust
use tcads::core::{AdsTypeSet, AdsTypeTarget};
use tcads::serde::{AdsTypeCache, TypeProvider};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    types.add::<[i16; 3]>()?;

    let mut cache = AdsTypeCache::new(types.target().pointer_size());
    cache.insert_all(types);

    let info = cache.get_type_info("ARRAY [0..2] OF INT").ok_or("no such type")?;
    let bytes = tcads::serde::to_vec(&[1i16, 2, 3], info, &cache)?;
    assert_eq!(bytes, [1, 0, 2, 0, 3, 0]);

    Ok(())
}
```

[Example 47][47] does this with a struct.

## Serve variables

An `AdsSymbolSet` gives each variable a name and a place in one block of memory:

```rust
use tcads::core::{AdsDescribeError, AdsSymbolSet, AdsTypeSet, AdsTypeTarget};

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let mut symbols = AdsSymbolSet::new();
    symbols.add::<i32>(&mut types, "MAIN.nCount")?;
    symbols.add::<[f64; 3]>(&mut types, "MAIN.aSpeed")?;

    let mut memory = vec![0; symbols.memory_size()];
    memory[..4].copy_from_slice(&5i32.to_le_bytes()); // MAIN.nCount := 5

    // A client asks for a part of a variable
    if let Some(symbol) = symbols.find(&types, "MAIN.aSpeed[2]") {
        println!("at byte {}", symbol.index_offset().as_u32()); // at byte 24
    }

    Ok(())
}
```

The set does not have the values, and it does not answer requests. Your server does that:

| A client reads                             | Answer                                            |
|--------------------------------------------|---------------------------------------------------|
| `IndexGroup::SYMBOL_UPLOAD_INFO2`          | `symbols.upload_info(&types).to_bytes()`          |
| `IndexGroup::SYMBOL_UPLOAD`                | `symbols.to_vec(encoding)`                        |
| `IndexGroup::DATA_TYPE_UPLOAD`             | `types.to_vec()`                                  |
| `IndexGroup::SYMBOL_INFO_BY_NAME_EX`       | `symbols.find(&types, name)`, then `to_vec(encoding)` |
| `IndexGroup::DATA_TYPE_INFO_BY_NAME_EX`    | `types.get(name)`, then `to_vec(encoding)`        |
| A value, by name, handle or address        | The part of your memory                           |

`encoding` is `types.target().encoding()`. TwinCAT 3.1.4026 stores names and comments as UTF-8, and older
versions as Windows-1252. The upload info tells the client which one it is.

[Example 48][48] is a complete server. We tested it with `AdsRuntime` and with Beckhoff's .NET library.

## Limits

- TwinCAT gives each type a GUID. For built-in types, strings and pointers, ours are the same. For your own
  types, nobody knows how TwinCAT makes them, so they get a GUID of their own. It stays the same until the type
  changes. If you need the one of a real PLC, set it with `guid = "..."`.
- The methods of a function block are only described. Your server has to answer the calls.
- For a method parameter that is a pointer to a pointer, a pointer to an array or an array of pointers, a PLC
  sends a GUID that none of its types has. Ours has the GUID of its type.
- A server is not a PLC. We tested it with ADS clients, but not with a PLC that reads from it.
- We compared the types with those of TwinCAT 3.1.4026 on 64-bit Windows and 3.1.4024 on Windows CE.
  `AdsTypeTarget::X64_4024` and `AdsTypeTarget::X86_4026` follow the same rules, but we had no such PLC.

[derive]: https://docs.rs/tcads-derive/latest/tcads_derive/derive.AdsType.html
[ads_methods]: https://docs.rs/tcads-derive/latest/tcads_derive/attr.ads_methods.html
[47]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/47_derive_types.rs
[48]: https://github.com/fisothemes/tcads-rs/blob/master/examples/src/bin/48_server_symbols.rs
