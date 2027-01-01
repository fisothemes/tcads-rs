#![doc = include_str!("../README.md")]

mod ads_methods;
mod ads_type;

use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, ItemImpl, parse_macro_input};

/// Describes a PLC type with a Rust type, by implementing `AdsType` from
/// [`tcads-core`](https://docs.rs/tcads-core).
///
/// A struct becomes a `STRUCT` with the same fields, an enum with a `repr` becomes an `ENUM`, and a struct
/// with one field and no name for it, such as `struct Speed(f64)`, becomes another name for the type
/// inside. Comments with `///` become comments of the PLC type.
///
/// Attributes of `serde` are ignored. `tcads-serde` matches struct fields by their order, so their names can
/// differ. It matches enum variants by name, so if you rename one here, rename it for `serde` too.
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
///     #[ads_type(name = "arLimits", bounds = 1..=2)]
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
/// | `methods` | The function block has methods. Describe them with [`macro@ads_methods`] |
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
/// | `extends` | The first field is what the type `EXTENDS`. Its fields and methods become those of this type |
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

/// Describes the methods of a function block, by implementing `AdsMethods` from
/// [`tcads-core`](https://docs.rs/tcads-core).
///
/// Put it on an `impl` block with the methods that a client can call (RPC). The function block needs
/// `#[ads_type(function_block, methods)]`. Comments with `///` become comments of the PLC.
///
/// The functions themselves do not change. This only describes them, so your server still has to answer the
/// calls.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
/// use tcads_derive::{AdsType, ads_methods};
///
/// #[derive(AdsType)]
/// #[ads_type(name = "FB_Calc", function_block, methods)]
/// struct Calculator {
///     calls: u32,
/// }
///
/// #[ads_methods]
/// impl Calculator {
///     /// Adds the numbers of a list
///     #[ads_type(name = "SumDints")]
///     fn sum(
///         &mut self,
///         #[ads_type(name = "nCount")] count: u32,
///         #[ads_type(name = "pData", length_is = count)] data: &[i32],
///         #[ads_type(name = "nLargest", out)] largest: &mut i32,
///     ) -> i32 {
///         self.calls += 1;
///         let data = &data[..count as usize];
///         *largest = data.iter().copied().max().unwrap_or_default();
///         data.iter().sum()
///     }
/// }
///
/// fn main() -> Result<(), AdsDescribeError> {
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///     let sum = &types.add::<Calculator>()?.method_infos()[0];
///     assert_eq!(sum.name(), "SumDints");
///
///     let params: Vec<_> = sum.parameters().iter().map(|param| param.type_name()).collect();
///     assert_eq!(params, ["UDINT", "POINTER TO DINT", "DINT"]);
///
///     // It is still a normal function
///     let (mut calculator, mut largest) = (Calculator { calls: 0 }, 0);
///     assert_eq!(calculator.sum(3, &[1, 5, 2], &mut largest), 8);
///     assert_eq!(largest, 5);
///     Ok(())
/// }
/// ```
///
/// # Parameters
///
/// | Rust | PLC |
/// |---|---|
/// | `a: i16`, `a: &Motor` | `VAR_INPUT` |
/// | `a: &mut i16` | `VAR_IN_OUT` |
/// | `a: &mut i16` with `out` | `VAR_OUTPUT` |
/// | `a: &[i32]` with `length_is = count` | A `POINTER TO DINT` with `TcRpcLengthIs`: a list of any length |
/// | `a: &mut [i32]` with `length_is = count` | The same, and the client gets the changed list back |
/// | `a: &mut [i32]` with `length_is = count, out` | A list that only the client gets |
///
/// `self` is not a parameter for a PLC, and it can be left out.
///
/// The length of a list is another parameter. TwinCAT needs it, and it has to come before the list. A list
/// cannot have arrays as its elements. Give the array a type of its own, such as `struct Row([i32; 3])`.
///
/// # Options for a method
///
/// | `#[ads_type(...)]` | Meaning |
/// |---|---|
/// | `name = "SumDints"` | The name in the PLC. Without it, the name of the Rust function |
/// | `returns(string = 80)` | The PLC type of the return value, if it is not the usual one for the Rust type |
/// | `attribute("name", "value")` | An attribute of the PLC code. TwinCAT 3.1.4024 does not send it |
/// | `skip` | The function is not a method in the PLC |
///
/// # Options for a parameter
///
/// | `#[ads_type(...)]` | Meaning |
/// |---|---|
/// | `name = "nCount"` | The name in the PLC. Without it, the name of the Rust parameter |
/// | `length_is = count` | The Rust name of the parameter with the length of the list |
/// | `out` | The method only returns the value, for a `&mut` |
/// | `as`, `string`, `wstring`, `bounds`, `range`, `unchecked`, `attribute` | The same as for a field of [`macro@AdsType`]. For a list, they are about one element |
#[proc_macro_attribute]
pub fn ads_methods(options: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as ItemImpl);
    ads_methods::expand(&options.into(), input, &quote!(::tcads_core)).into()
}

/// The same macro for `tcads::derive`.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn __tcads_ads_methods(options: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as ItemImpl);
    ads_methods::expand(&options.into(), input, &quote!(::tcads::core)).into()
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
/// The length of a list:
/// ```compile_fail,E0277
/// struct A;
/// #[tcads_derive::ads_methods]
/// impl A { fn sum(count: f32, #[ads_type(length_is = count)] data: &[i32]) {} }
/// ```
/// A text as a parameter without a length:
/// ```compile_fail,E0277
/// struct A;
/// #[tcads_derive::ads_methods]
/// impl A { fn greet(name: &str) {} }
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
/// #[tcads_derive::ads_methods]
/// impl A {
///     fn sum(count: u32, #[ads_type(length_is = count)] data: &[i32]) {}
///     fn greet(#[ads_type(string = 10)] name: &str) {}
/// }
/// ```
#[cfg(doctest)]
struct Mistakes;
