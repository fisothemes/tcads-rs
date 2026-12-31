#![doc = include_str!("../README.md")]

mod ads_type;

use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, parse_macro_input};

/// Says which PLC type a Rust type is, by implementing `AdsType` from
/// [`tcads-core`](https://docs.rs/tcads-core).
///
/// A struct becomes a `STRUCT` with the same fields, an enum with a `repr` becomes an `ENUM`, and a struct
/// with one field and no name for it, such as `struct Speed(f64)`, becomes another name for the type
/// inside. Comments with `///` become comments of the PLC type.
///
/// Attributes of `serde` are ignored. If you rename a field for one of them, rename it for the other too.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
/// use tcads_derive::AdsType;
///
/// /// A motor of the conveyor
/// #[derive(AdsType)]
/// #[ads_type(name = "ST_Motor")]
/// struct Motor {
///     #[ads_type(name = "fSpeed")]
///     speed: f64,
///     #[ads_type(name = "nStatus", as = WORD)]
///     status: u16,
///     #[ads_type(name = "sName", string = 20)]
///     name: String,
///     #[ads_type(name = "aLimits", bounds = 1..=2)]
///     limits: [i32; 2],
/// }
///
/// fn main() -> Result<(), AdsDescribeError> {
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///     let motor = types.add::<Motor>()?;
///
///     let fields: Vec<_> = motor.field_infos().iter().map(|field| field.type_name()).collect();
///     assert_eq!(fields, ["LREAL", "WORD", "STRING(20)", "ARRAY [1..2] OF DINT"]);
///     Ok(())
/// }
/// ```
///
/// # Options for a type
///
/// | `#[ads_type(...)]` | Meaning |
/// |---|---|
/// | `name = "ST_Motor"` | The name in the PLC. Without it, the name of the Rust type |
/// | `attribute("name", "value")` | An attribute of the PLC code. The value can be left out |
/// | `guid = "6ba7b810-..."` | The GUID, for example to match a real PLC |
/// | `pack = 1` | Like the attribute `pack_mode`: 0, 1, 2, 4 or 8 |
/// | `size = 16`, `size(8, 16)` | Checks the size while compiling. Two numbers are for a PLC with 4-byte and with 8-byte pointers |
/// | `union` | A `UNION`: all fields start at the same place |
/// | `function_block` | A `FUNCTION_BLOCK` |
/// | `implements(IDrive)` | An interface of the function block |
/// | `methods` | The function block has the methods that you describe with `AdsMethods` |
/// | `interface` | An `INTERFACE`, for a struct without fields |
/// | `tcom_interface` | A TcCOM interface, which needs its `guid` |
///
/// # Options for a field
///
/// | `#[ads_type(...)]` | Meaning |
/// |---|---|
/// | `name = "fSpeed"` | The name in the PLC. Without it, the name of the Rust field |
/// | `as = WORD` | The PLC type, if it is not the usual one for the Rust type |
/// | `string = 20`, `wstring = 20` | A `STRING(20)` or `WSTRING(20)`, for a `String` |
/// | `bounds = 1..=3` | The bounds of an array. For two dimensions, use `bounds(0..=1, 1..=3)` with `[[T; 3]; 2]` |
/// | `range = 0..=100` | An integer that has only these values, like `INT (0..100)` |
/// | `unchecked` | Turns off the check whether the Rust type can hold the PLC type |
/// | `attribute("name", "value")` | An attribute of the PLC code |
/// | `extends` | The first field is what the type `EXTENDS`. Its fields become fields of this type |
/// | `hidden` | The field needs space, but a client does not see it |
/// | `skip` | The field does not exist in the PLC |
/// | `persistent`, `ignore_persistent`, `init_on_reset` | What the PLC does with the value when it restarts |
/// | `shared` | One value for all instances, like `VAR_STAT` |
/// | `property` | A property of a function block |
///
/// A value of an enum can have `name` and `attribute`.
///
/// # Types for `as`
///
/// These names work without a `use`, and always mean the PLC type:
///
/// | Name | Rust type |
/// |---|---|
/// | `BIT` | `bool` |
/// | `BYTE`, `WORD`, `DWORD`, `LWORD` | `u8`, `u16`, `u32`, `u64` |
/// | `TIME`, `DATE`, `TIME_OF_DAY`, `DT`, `DATE_AND_TIME` | `u32` |
/// | `LTIME`, `LDATE`, `LTIME_OF_DAY`, `LDATE_AND_TIME` | `u64` |
/// | `HRESULT` | `i32` or `u32` |
/// | `UXINT`, `XWORD`, `PVOID`, `__UXINT`, `__XWORD` | `u64` |
/// | `XINT`, `__XINT` | `i64` |
/// | `StringOf<20>`, `WStringOf<20>` | `String` |
/// | `PointerTo<T>`, `ReferenceTo<T>` | `u64` |
///
/// `T` can be one of these names, a number of Rust, or your own type. `[WORD; 4]` is an array of them.
///
/// # What is checked while compiling
///
/// - Names that a PLC does not accept, and names that differ only in upper and lower case
/// - Fields that have no PLC type, and Rust types that cannot hold the values of `as`
/// - Bounds that do not fit the length of an array, and ranges that do not fit in the type
/// - The size of the type, if you set `size`
///
/// For a type with generic parameters, most of this is checked where you use it.
#[proc_macro_derive(AdsType, attributes(ads_type))]
pub fn derive_ads_type(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    ads_type::expand(&input, &quote!(::tcads_core)).into()
}

/// The same macro for `tcads::derive`, because users of `tcads` do not have `tcads_core` as a dependency.
#[doc(hidden)]
#[proc_macro_derive(__TcadsAdsType, attributes(ads_type))]
pub fn derive_tcads_ads_type(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    ads_type::expand(&input, &quote!(::tcads::core)).into()
}

/// Types that must not compile. Each example compiles without the mistake that its first line names.
///
/// The size:
/// ```compile_fail,E0080
/// #[derive(tcads_derive::AdsType)]
/// #[ads_type(size = 3)]
/// struct A { a: i16 }
/// ```
/// The size for one kind of PLC:
/// ```compile_fail,E0080
/// #[derive(tcads_derive::AdsType)]
/// #[ads_type(size(8, 8))]
/// struct A { #[ads_type(as = PVOID)] a: u64 }
/// ```
/// The Rust type for a `WORD`:
/// ```compile_fail,E0277
/// #[derive(tcads_derive::AdsType)]
/// struct A { #[ads_type(as = WORD)] a: u32 }
/// ```
/// The length for the bounds:
/// ```compile_fail,E0080
/// #[derive(tcads_derive::AdsType)]
/// struct A { #[ads_type(bounds = 1..=4)] a: [i16; 3] }
/// ```
/// The range:
/// ```compile_fail,E0080
/// #[derive(tcads_derive::AdsType)]
/// struct A { #[ads_type(range = 0..=300)] a: u8 }
/// ```
/// A string without a length:
/// ```compile_fail,E0277
/// #[derive(tcads_derive::AdsType)]
/// struct A { a: String }
/// ```
/// The same without mistakes:
/// ```
/// #[derive(tcads_derive::AdsType)]
/// #[ads_type(size(28, 32))]
/// struct A {
///     #[ads_type(as = PVOID)] a: u64,
///     #[ads_type(as = WORD)] b: u16,
///     #[ads_type(bounds = 1..=4)] c: [i16; 4],
///     #[ads_type(range = 0..=100)] d: u8,
///     #[ads_type(string = 10)] e: String,
/// }
/// ```
#[cfg(doctest)]
struct Mistakes;
