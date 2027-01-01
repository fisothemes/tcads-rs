//! The types that are built into TwinCAT.
//!
//! Rust has only one 16-bit type without a sign, but a PLC has `UINT` and `WORD`. `u16` is `UINT`, and
//! for `WORD` there is a label here. A label is only a name for the compiler and never has a value. The
//! derive macro turns `as = WORD` into the label, so users do not see it.

use super::super::{AdsTypeFlags, AdsTypeId, AdsTypeSet};
use super::layout::Layout;
use super::{AdsType, AdsTypeFormatter, AdsTypeTarget, Result};
use std::borrow::Cow;
use std::marker::PhantomData;

/// `DisplayMinValue` and `DisplayMaxValue`
type Limits = (&'static str, &'static str);

const NO_LIMITS: Option<Limits> = None;

macro_rules! labels {
    ($($(#[$meta:meta])* $label:ident,)*) => {
        $($(#[$meta])* #[allow(non_camel_case_types)] pub enum $label {})*
    };
}

labels! {
    BIT, BYTE, WORD, DWORD, LWORD, TIME, DATE, TIME_OF_DAY, DT, DATE_AND_TIME, LTIME, LDATE,
    LTIME_OF_DAY, LDATE_AND_TIME, HRESULT, PVOID, UXINT, XINT, XWORD, __UXINT, __XINT, __XWORD,
}

/// Types that look the same on every PLC.
macro_rules! numbers {
    ($($type:ty, $name:literal, $guid:literal, $size:literal, $id:ident, $base:literal, $limits:expr;)*) => {
        $(impl AdsType for $type {
            const LAYOUT: Option<Layout> = Some(Layout::new($size, $size));

            fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
                $name.into()
            }

            fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
                f.built_in($guid, $size, AdsTypeId::$id, |model| {
                    model.type_name = $base.into();
                    model.attributes = display($limits);
                })
            }
        })*
    };
}

numbers! {
    bool, "BOOL", 0x30, 1, Bit, "BYTE", Some(("0", "1"));
    BYTE, "BYTE", 0x01, 1, UInt8, "", Some(("0", "#xff"));
    u8, "USINT", 0x02, 1, UInt8, "", Some(("0", "#xff"));
    i8, "SINT", 0x03, 1, Int8, "", Some(("#x80", "#x7f"));
    WORD, "WORD", 0x04, 2, UInt16, "", Some(("0", "#xffff"));
    u16, "UINT", 0x05, 2, UInt16, "", Some(("0", "#xffff"));
    i16, "INT", 0x06, 2, Int16, "", Some(("#x8000", "#x7fff"));
    DWORD, "DWORD", 0x07, 4, UInt32, "", Some(("0", "#xffffffff"));
    u32, "UDINT", 0x08, 4, UInt32, "", Some(("0", "#xffffffff"));
    i32, "DINT", 0x09, 4, Int32, "", Some(("#x80000000", "#x7fffffff"));
    LWORD, "LWORD", 0x0a, 8, UInt64, "", Some(("0", "#xffffffffffffffff"));
    u64, "ULINT", 0x0b, 8, UInt64, "", Some(("0", "#xffffffffffffffff"));
    i64, "LINT", 0x0c, 8, Int64, "", Some(("#x8000000000000000", "#x7fffffffffffffff"));
    f32, "REAL", 0x0d, 4, Real32, "", Some(("-10000", "10000"));
    f64, "LREAL", 0x0e, 8, Real64, "", Some(("-10000", "10000"));
    HRESULT, "HRESULT", 0x19, 4, BigType, "DINT", NO_LIMITS;
    TIME, "TIME", 0x48, 4, UInt32, "", NO_LIMITS;
    DATE, "DATE", 0x49, 4, UInt32, "", NO_LIMITS;
    TIME_OF_DAY, "TIME_OF_DAY", 0x4b, 4, UInt32, "", NO_LIMITS;
    DT, "DT", 0x4c, 4, UInt32, "", NO_LIMITS;
    DATE_AND_TIME, "DATE_AND_TIME", 0x4d, 4, UInt32, "", NO_LIMITS;
}

fn display(limits: Option<Limits>) -> Vec<(String, String)> {
    let Some((low, high)) = limits else {
        return Vec::new();
    };
    vec![
        ("DisplayMinValue".into(), low.into()),
        ("DisplayMaxValue".into(), high.into()),
    ]
}

impl AdsType for BIT {
    const LAYOUT: Option<Layout> = Some(Layout::BIT);

    fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
        "BIT".into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        f.built_in(0x10, 1, AdsTypeId::Bit, |model| {
            model.flags = AdsTypeFlags::BIT_VALUES;
            model.field_flags = AdsTypeFlags::BIT_VALUES;
            model.attributes = display(Some(("0", "1")));
        })
    }
}

impl AdsType for LTIME {
    const LAYOUT: Option<Layout> = Some(Layout::new(8, 8));

    fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
        "LTIME".into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        let type_id = if f.target().is_4026() {
            AdsTypeId::UInt64
        } else {
            AdsTypeId::BigType
        };
        f.built_in(0x4e, 8, type_id, |_| {})
    }
}

/// Date types with 8 bytes, which TwinCAT 3.1.4024 does not have.
macro_rules! long_dates {
    ($($type:ident, $guid:literal;)*) => {
        $(impl AdsType for $type {
            const LAYOUT: Option<Layout> = Some(Layout::new(8, 8));

            fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
                stringify!($type).into()
            }

            fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
                f.needs_4026()?;
                f.built_in($guid, 8, AdsTypeId::UInt64, |_| {})
            }
        })*
    };
}

long_dates! {
    LDATE, 0x52;
    LTIME_OF_DAY, 0x55;
    LDATE_AND_TIME, 0x56;
}

/// Integers with the size of a pointer of the PLC, not of this computer.
macro_rules! pointer_sized {
    ($($type:ident, $guid:literal, $small:expr, $large:expr;)*) => {
        $(impl AdsType for $type {
            const LAYOUT: Option<Layout> = Some(Layout::POINTER);

            fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
                stringify!($type).into()
            }

            fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
                let size = f.target().pointer_size().into();
                f.built_in($guid, size, AdsTypeId::BigType, |model| {
                    model.attributes = display(Some($small));
                    let (low, high) = $large;
                    model.attributes.push(("DisplayMinValueX64".into(), low.into()));
                    model.attributes.push(("DisplayMaxValueX64".into(), high.into()));
                })
            }
        })*
    };
}

pointer_sized! {
    UXINT, 0x71, ("0", "#xffffffff"), ("0", "#xffffffffffffffff");
    XINT, 0x72, ("#x80000000", "#x7fffffff"), ("#x8000000000000000", "#x7fffffffffffffff");
    XWORD, 0x73, ("0", "#xffffffff"), ("0", "#xffffffffffffffff");
}

/// The flags of a field that is a `PVOID`.
pub(crate) fn pvoid_field_flags(target: AdsTypeTarget) -> AdsTypeFlags {
    let mut flags = AdsTypeFlags::IGNORE_PERSIST;
    flags.set(
        AdsTypeFlags::CONTAINS_ONLINE_CHANGE_PTR_REF,
        target.is_4026(),
    );
    flags
}

/// A pointer without a type. TwinCAT does not count it as a pointer, but an online change can move
/// what it points to.
impl AdsType for PVOID {
    const LAYOUT: Option<Layout> = Some(Layout::POINTER);

    fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
        "PVOID".into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        let target = f.target();
        let size = target.pointer_size().into();
        f.built_in(0x18, size, AdsTypeId::BigType, |model| {
            model.type_name = "UXINT".into();
            model.field_flags = pvoid_field_flags(target);
        })
    }
}

/// `__XINT` and the like are not types. The PLC compiler puts another type in their place.
macro_rules! replaced {
    ($($type:ident, $small:ty, $large:ty;)*) => {
        $(impl AdsType for $type {
            const LAYOUT: Option<Layout> = Some(Layout::POINTER);

            fn name(target: &AdsTypeTarget) -> Cow<'static, str> {
                if target.pointer_size() == 4 {
                    <$small>::name(target)
                } else {
                    <$large>::name(target)
                }
            }

            fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
                if f.target().pointer_size() == 4 {
                    <$small>::describe(f)
                } else {
                    <$large>::describe(f)
                }
            }
        })*
    };
}

replaced! {
    __XINT, i32, i64;
    __UXINT, u32, u64;
    __XWORD, DWORD, LWORD;
}

/// `STRING(N)`
pub enum StringOf<const N: u32> {}

impl<const N: u32> AdsType for StringOf<N> {
    const LAYOUT: Option<Layout> = Some(Layout::new(N + 1, 1));

    fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
        format!("STRING({N})").into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        f.string(N)
    }
}

/// `WSTRING(N)`
pub enum WStringOf<const N: u32> {}

impl<const N: u32> AdsType for WStringOf<N> {
    const LAYOUT: Option<Layout> = Some(Layout::new(2 * (N + 1), 2));

    fn name(_: &AdsTypeTarget) -> Cow<'static, str> {
        format!("WSTRING({N})").into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        f.wide_string(N)
    }
}

/// `POINTER TO T`
pub struct PointerTo<T>(PhantomData<T>);

impl<T: AdsType> AdsType for PointerTo<T> {
    const LAYOUT: Option<Layout> = Some(Layout::POINTER);

    fn name(target: &AdsTypeTarget) -> Cow<'static, str> {
        format!("POINTER TO {}", T::name(target)).into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        f.pointer::<T>()
    }
}

/// `REFERENCE TO T`
pub struct ReferenceTo<T>(PhantomData<T>);

impl<T: AdsType> AdsType for ReferenceTo<T> {
    const LAYOUT: Option<Layout> = Some(Layout::POINTER);

    fn name(target: &AdsTypeTarget) -> Cow<'static, str> {
        format!("REFERENCE TO {}", T::name(target)).into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        f.reference::<T>()
    }
}

/// `T (LOW..HIGH)`
pub struct SubRange<T, const LOW: i128, const HIGH: i128>(PhantomData<T>);

impl<T: AdsType, const LOW: i128, const HIGH: i128> AdsType for SubRange<T, LOW, HIGH> {
    const LAYOUT: Option<Layout> = T::LAYOUT;

    fn name(target: &AdsTypeTarget) -> Cow<'static, str> {
        format!("{} ({LOW}..{HIGH})", T::name(target)).into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        f.sub_range::<T>(LOW, HIGH)
    }
}

/// One dimension of an array, with its first index and length. `Bound<0, 2, Bound<1, 3>>` is
/// `[0..1,1..3]`.
pub struct Bound<const LOW: i32, const N: usize, Next = ()>(PhantomData<Next>);

pub trait Bounds {
    const LENGTH: u64;

    fn list(dimensions: &mut Vec<(i32, usize)>);
}

impl Bounds for () {
    const LENGTH: u64 = 1;

    fn list(_: &mut Vec<(i32, usize)>) {}
}

impl<const LOW: i32, const N: usize, Next: Bounds> Bounds for Bound<LOW, N, Next> {
    const LENGTH: u64 = N as u64 * Next::LENGTH;

    fn list(dimensions: &mut Vec<(i32, usize)>) {
        dimensions.push((LOW, N));
        Next::list(dimensions);
    }
}

/// `ARRAY [..] OF T`
pub struct Array<T, B>(PhantomData<(T, B)>);

impl<T: AdsType, B: Bounds> AdsType for Array<T, B> {
    const LAYOUT: Option<Layout> = Layout::array(T::LAYOUT, B::LENGTH);

    fn name(target: &AdsTypeTarget) -> Cow<'static, str> {
        let mut dimensions = Vec::new();
        B::list(&mut dimensions);
        let bounds = dimensions
            .iter()
            .map(|(low, length)| (i64::from(*low), i64::from(*low) + *length as i64 - 1));
        array_name(bounds, &T::name(target)).into()
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        let mut dimensions = Vec::new();
        B::list(&mut dimensions);
        let dimensions: Vec<_> = dimensions
            .into_iter()
            .map(|(low, length)| (low, u32::try_from(length).unwrap_or(u32::MAX)))
            .collect();
        f.array::<T>(&dimensions)
    }
}

/// An array of Rust starts at 0.
impl<T: AdsType, const N: usize> AdsType for [T; N] {
    const LAYOUT: Option<Layout> = Layout::array(T::LAYOUT, N as u64);

    fn name(target: &AdsTypeTarget) -> Cow<'static, str> {
        Array::<T, Bound<0, N>>::name(target)
    }

    fn describe(f: &mut AdsTypeFormatter<'_>) -> Result {
        Array::<T, Bound<0, N>>::describe(f)
    }
}

/// `ARRAY [0..1,1..3] OF INT`
pub(crate) fn array_name(bounds: impl Iterator<Item = (i64, i64)>, item: &str) -> String {
    let bounds: Vec<_> = bounds.map(|(low, high)| format!("{low}..{high}")).collect();
    format!("ARRAY [{}] OF {item}", bounds.join(","))
}

/// Adds a built-in type by its name. `false` if there is none.
pub(crate) fn add(set: &mut AdsTypeSet, name: &str) -> Result<bool> {
    macro_rules! find {
        ($($type:ty),* $(,)?) => {
            $(if <$type>::name(&set.target()) == name {
                set.need::<$type>()?;
                return Ok(true);
            })*
        };
    }
    find!(
        bool,
        u8,
        i8,
        u16,
        i16,
        u32,
        i32,
        u64,
        i64,
        f32,
        f64,
        BIT,
        BYTE,
        WORD,
        DWORD,
        LWORD,
        TIME,
        DATE,
        TIME_OF_DAY,
        DT,
        DATE_AND_TIME,
        LTIME,
        LDATE,
        LTIME_OF_DAY,
        LDATE_AND_TIME,
        HRESULT,
        PVOID,
        UXINT,
        XINT,
        XWORD,
    );
    Ok(false)
}

/// Says that a Rust type can hold the values of a PLC type. The derive macro checks it for `as` and the
/// like.
#[diagnostic::on_unimplemented(
    message = "`{R}` cannot hold a value of the PLC type `{Self}`",
    note = "if you know that it can, add `unchecked` to the attribute"
)]
pub trait Holds<R: ?Sized> {}

macro_rules! holds {
    ($($type:ty: $($rust:ty),*;)*) => { $($(impl Holds<$rust> for $type {})*)* };
}

holds! {
    bool: bool; BIT: bool;
    u8: u8; i8: i8; u16: u16; i16: i16; u32: u32; i32: i32; u64: u64; i64: i64;
    f32: f32; f64: f64;
    BYTE: u8; WORD: u16; DWORD: u32; LWORD: u64;
    TIME: u32; DATE: u32; TIME_OF_DAY: u32; DT: u32; DATE_AND_TIME: u32;
    LTIME: u64; LDATE: u64; LTIME_OF_DAY: u64; LDATE_AND_TIME: u64;
    HRESULT: i32, u32;
    PVOID: u64; UXINT: u64; XWORD: u64; XINT: i64; __UXINT: u64; __XWORD: u64; __XINT: i64;
}

impl<const N: u32> Holds<String> for StringOf<N> {}
impl<const N: u32> Holds<String> for WStringOf<N> {}
impl<T> Holds<u64> for PointerTo<T> {}
impl<T> Holds<u64> for ReferenceTo<T> {}
impl<R, T: Holds<R>, const LOW: i128, const HIGH: i128> Holds<R> for SubRange<T, LOW, HIGH> {}
impl<R, T: Holds<R>, const N: usize> Holds<[R; N]> for [T; N] {}
impl<R, T: Holds<R>, const LOW: i32, const N: usize> Holds<[R; N]> for Array<T, Bound<LOW, N>> {}
impl<R, T, const LOW: i32, const N: usize, const LOW2: i32, const N2: usize, Next> Holds<[R; N]>
    for Array<T, Bound<LOW, N, Bound<LOW2, N2, Next>>>
where
    Array<T, Bound<LOW2, N2, Next>>: Holds<R>,
{
}

/// Compiles only if `R` can hold the values of `P`.
pub const fn check_holds<P: Holds<R> + ?Sized, R: ?Sized>() {}

/// The Rust types that can hold the length of a list. The macro `ads_methods` checks it for `length_is`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the length of a list",
    note = "use an integer, such as `u32`"
)]
pub trait ListLength {}

macro_rules! list_lengths {
    ($($type:ty),*) => { $(impl ListLength for $type {})* };
}

list_lengths!(u8, i8, u16, i16, u32, i32, u64, i64);

/// Compiles only if `T` can be the length of a list.
pub const fn check_list_length<T: ListLength>() {}
