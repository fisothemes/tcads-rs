# GUIDs of PLC types

Every PLC type has a GUID of 16 bytes. Built-in types and strings have a fixed one. The GUID of a pointer or
reference follows from its target. The rule for all other types is unknown.

| Type                    | GUID                                                       |
|-------------------------|------------------------------------------------------------|
| Built-in, such as `INT` | `18071995-0000-0000-0000-0000000000xx`                     |
| `STRING(n)`             | `18071995-0000-0000-0000-0001nnnnnnnn`                     |
| `WSTRING(n)`            | `18071995-0000-0000-0000-0002nnnnnnnn`                     |
| `POINTER TO T`          | `0840a555-1bad-89a5-aa21-0d2629c1df41` XOR the GUID of `T` |
| `REFERENCE TO T`        | `7edd398d-11ef-a65e-9754-46ef4082951f` XOR the GUID of `T` |
| Anything else           | Unknown, see [Other types](#other-types)                   |

> [!NOTE]
> Beckhoff doesn't document these rules. They were worked out from the type descriptions of real PLCs, and can
> change with any TwinCAT version.

## Built-in types

`xx` is the number of the type, in hexadecimal:

| Type    | `xx` | Type       | `xx` | Type             | `xx` |
|---------|------|------------|------|------------------|------|
| `BYTE`  | `01` | `OTCID`    | `0f` | `DATE`           | `49` |
| `USINT` | `02` | `BIT`      | `10` | `TIME_OF_DAY`    | `4b` |
| `SINT`  | `03` | `PVOID`    | `18` | `DT`             | `4c` |
| `WORD`  | `04` | `HRESULT`  | `19` | `DATE_AND_TIME`  | `4d` |
| `UINT`  | `05` | `PCCH`     | `1a` | `LTIME`          | `4e` |
| `INT`   | `06` | `PTCID`    | `1c` | `LDATE`          | `52` |
| `DWORD` | `07` | `PTCGP`    | `1d` | `LTIME_OF_DAY`   | `55` |
| `UDINT` | `08` | `GUID`     | `21` | `LDATE_AND_TIME` | `56` |
| `DINT`  | `09` | `CLSID`    | `24` | `TCOM_STATE`     | `61` |
| `LWORD` | `0a` | `IID`      | `25` | `UXINT`          | `71` |
| `ULINT` | `0b` | `BOOL`     | `30` | `XINT`           | `72` |
| `LINT`  | `0c` | `AMSNETID` | `41` | `XWORD`          | `73` |
| `REAL`  | `0d` | `AMSADDR`  | `42` |                  |      |
| `LREAL` | `0e` | `TIME`     | `48` |                  |      |

## Strings

`nnnnnnnn` is the declared length in hexadecimal, without the null terminator:

| Type             | GUID                                   |
|------------------|----------------------------------------|
| `STRING(80)`     | `18071995-0000-0000-0000-000100000050` |
| `WSTRING(80)`    | `18071995-0000-0000-0000-000200000050` |
| `STRING(100000)` | `18071995-0000-0000-0000-0001000186a0` |

## Pointers and references

The GUID of the target is combined with a constant, bit by bit with XOR:

```text
    0840a555-1bad-89a5-aa21-0d2629c1df41    Constant for pointers
XOR 18071995-0000-0000-0000-000000000006    INT
  = 1047bcc0-1bad-89a5-aa21-0d2629c1df47    POINTER TO INT
```

References have their own constant, so `REFERENCE TO INT` is `66da2018-11ef-a65e-9754-46ef40829519`.

### Pointers to pointers

Two XORs with the same constant cancel out. On TwinCAT 3.1.4024, `POINTER TO POINTER TO INT` therefore has the
GUID of `INT`.

TwinCAT 3.1.4026 uses another rule for pointers and references to pointers. It is unknown:

| Type                          | 3.1.4024                               | 3.1.4026                               |
|-------------------------------|----------------------------------------|----------------------------------------|
| `POINTER TO POINTER TO INT`   | `18071995-0000-0000-0000-000000000006` | `91cc2aba-2fca-17bc-4c1f-825513d381cc` |
| `POINTER TO POINTER TO DINT`  | `18071995-0000-0000-0000-000000000009` | `62d17e27-c72e-8b7e-b060-8b98f7f237ac` |
| `REFERENCE TO POINTER TO INT` | `6e9a854d-0a42-2ffb-3d75-4bc969434a58` | `0fa34244-df81-512f-f807-6196c67fdab0` |

## Other types

Structs, unions, enums, aliases, arrays, sub-ranges, function blocks and interfaces get a new GUID when their
declaration changes:

| Change                             | New GUID  |
|------------------------------------|-----------|
| Name of the type or a field        | Yes       |
| Type or order of the fields        | Yes       |
| Comment, pragma or default value   | Yes       |
| Name or value in an enum           | Yes       |
| New method                         | Yes       |
| Any of these in a type it contains | Yes       |
| Body of a function block           | No        |
| Rebuild without changes            | Sometimes |

A rebuild changes the GUID if TwinCAT stores an address or a generated number in the type. This was seen with:

- Function blocks with a property that has the pragma `monitoring := call`
- Function blocks of the library `Tc3_EventLogger`
- An enum on TwinCAT 3.1.4024

Every type that contains one of them gets a new GUID too.

> [!WARNING]
> Don't use a GUID to identify a type. It can change with every build, it can differ between two PLCs with the
> same code, and on TwinCAT 3.1.4024 two types can share one. Use the name.

A new GUID doesn't mean a new layout. Two descriptions can also be equal except for the GUID, because TwinCAT
doesn't send every comment, pragma and default value.

## Fields and method parameters

A field or parameter has the GUID of its type, with these exceptions:

- Pointers and references to pointers
- Pointers and references to arrays
- Arrays of pointers

Their GUID belongs to no type in the PLC, and its rule is unknown. It is the same for fields and parameters,
and on TwinCAT 3.1.4024 and 3.1.4026:

| Type of the field or parameter     | GUID                                   |
|------------------------------------|----------------------------------------|
| `POINTER TO POINTER TO INT`        | `408b710b-48a5-8e7b-af69-c9e1005ad0b9` |
| `REFERENCE TO POINTER TO INT`      | `07033c58-369f-1b81-04ab-3015805fe810` |
| `POINTER TO ARRAY [0..3] OF INT`   | `9e6d1410-9f8d-d02f-0d0e-b374432bf9a9` |
| `REFERENCE TO ARRAY [0..3] OF INT` | `09cbb2cc-e1da-31d7-0f6c-e39111977761` |
| `ARRAY [0..1] OF POINTER TO INT`   | `5cc51001-90a2-3e9a-b872-4fe6f56174e2` |

## GUIDs in `tcads`

`AdsTypeSet` follows the rules above. Where the rule is unknown, it calculates a GUID from the description of
the type. That GUID is stable, but not the one of TwinCAT. Fields and parameters always get the GUID of their
type.

To set the GUID of a type yourself, use the option `guid`:

```rust
use tcads::derive::AdsType;

#[derive(AdsType)]
#[ads_type(name = "ST_Motor", guid = "6ba7b810-9dad-11d1-80b4-00c04fd430c8")]
struct Motor {
    #[ads_type(name = "fSpeed")]
    speed: f64,
}
```

A PLC sends the first three groups of a GUID in little-endian. `Guid` keeps and prints the bytes in the order
they arrive. `swap_fields` converts them to the usual notation:

```rust
use tcads::core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};

fn main() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);

    if let Some(guid) = types.add::<i16>()?.guid().cloned() {
        println!("{guid}"); // 95190718-0000-0000-0000-000000000006
        println!("{}", guid.swap_fields()); // 18071995-0000-0000-0000-000000000006
    }

    Ok(())
}
```

## Tested with

| Target                     | TwinCAT  | Pointer size |
|----------------------------|----------|--------------|
| Beckhoff RT Linux          | 3.1.4026 | 8 bytes      |
| Windows, user-mode runtime | 3.1.4026 | 8 bytes      |
| Windows CE                 | 3.1.4024 | 4 bytes      |

TwinCAT/BSD and TwinCAT 3.1.4022 were not tested.

## Further reading

- [Creating PLC types and variables](creating-types.md)
