//! Creates types, for a test or for a server that acts as a PLC.
//!
//! A type implements [`AdsType`], usually with the derive macro from
//! [`tcads-derive`](https://docs.rs/tcads-derive). An [`AdsTypeSet`](super::AdsTypeSet) collects the
//! types and turns them into the [`AdsTypeInfo`](super::AdsTypeInfo) that a PLC would send.

pub(crate) mod builtin;
mod formatter;
pub(crate) mod guid_rules;
pub(crate) mod layout;
pub(crate) mod model;
mod target;
pub(crate) mod write;

pub use formatter::{
    AdsEnumFormatter, AdsFieldOptions, AdsMethodFormatter, AdsMethodsFormatter, AdsStructFormatter,
    AdsTypeFormatter, AdsValueOptions,
};
pub(crate) use formatter::{indirect_field_flags, invalid};
pub use target::AdsTypeTarget;

use crate::ads::error::AdsDescribeError;
use layout::Layout;
use std::borrow::Cow;

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

/// A Rust type that says which PLC type it is.
///
/// It is similar to [`Debug`](std::fmt::Debug): you can derive it, and a formatter does the work. But it
/// describes the type and not a value, so there is no `self`.
///
/// The numbers of Rust already have a PLC type:
///
/// | Rust | PLC | Rust | PLC | Rust | PLC |
/// |---|---|---|---|---|---|
/// | `bool` | `BOOL` | `u16` | `UINT` | `i16` | `INT` |
/// | `f32` | `REAL` | `u32` | `UDINT` | `i32` | `DINT` |
/// | `f64` | `LREAL` | `u64` | `ULINT` | `i64` | `LINT` |
/// | `u8` | `USINT` | `i8` | `SINT` | `[T; 3]` | `ARRAY [0..2] OF T` |
///
/// # Example
///
/// The derive macro writes this for you:
///
/// ```
/// use std::borrow::Cow;
/// use tcads_core::{AdsDescribeError, AdsType, AdsTypeFormatter, AdsTypeSet, AdsTypeTarget};
///
/// struct Motor;
///
/// impl AdsType for Motor {
///     fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
///         "ST_Motor".into()
///     }
///
///     fn describe(f: &mut AdsTypeFormatter<'_>) -> Result<(), AdsDescribeError> {
///         f.structure()
///             .field::<bool>("bRunning")
///             .field_named("nStatus", "WORD")
///             .finish()
///     }
/// }
///
/// fn main() -> Result<(), AdsDescribeError> {
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///     let motor = types.add::<Motor>()?;
///
///     assert_eq!(motor.name(), "ST_Motor");
///     assert_eq!(motor.field_infos()[1].type_name(), "WORD");
///     Ok(())
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not say which PLC type it is",
    note = "derive `AdsType` for your own types",
    note = "for a `String`, set the length with `#[ads_type(string = 80)]`",
    note = "for any other type, name the PLC type with `#[ads_type(as = ...)]`"
)]
pub trait AdsType {
    /// Size and alignment, if they are known while compiling. Only the checks of the derive macro use it.
    #[doc(hidden)]
    const LAYOUT: Option<Layout> = None;

    /// The name of the type in the PLC.
    ///
    /// It can depend on the PLC. `__XINT`, for example, is `DINT` or `LINT`.
    fn name(target: &AdsTypeTarget) -> Cow<'static, str>;

    /// Says what the type is.
    fn describe(f: &mut AdsTypeFormatter<'_>) -> std::result::Result<(), AdsDescribeError>;
}

/// The methods of a function block that a client can call (RPC).
///
/// A derive macro sees only the fields of a struct, so the methods are written by hand. Add
/// `#[ads_type(function_block, methods)]` to the struct, or call [`AdsStructFormatter::methods`].
///
/// This only describes the methods. A server has to answer the calls itself.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsMethods, AdsMethodsFormatter};
///
/// struct Calculator;
///
/// impl AdsMethods for Calculator {
///     fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
///         f.method("Add").input::<i16>("a").input::<i16>("b").returns::<i32>();
///         f.method("Reset");
///     }
/// }
/// ```
pub trait AdsMethods {
    /// Describes each method.
    fn describe_methods(f: &mut AdsMethodsFormatter<'_>);
}
