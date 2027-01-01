//! A function block starts with pointers for its interfaces. The sizes for 8-byte pointers are those of
//! a program that TwinCAT 3.1.4026 compiled. The `size` options check them while compiling too.

#![allow(dead_code)]

use tcads_core::{AdsDescribeError, AdsType, AdsTypeSet, AdsTypeTarget};
use tcads_derive::AdsType;

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

#[derive(AdsType)]
#[ads_type(name = "I_A", interface)]
struct A;

#[derive(AdsType)]
#[ads_type(name = "I_B", interface)]
struct B;

#[derive(AdsType)]
#[ads_type(name = "I_C", interface)]
struct C;

/// In the PLC, it extends `I_A`.
#[derive(AdsType)]
#[ads_type(name = "I_Kid", interface)]
struct Kid;

/// Declares a function block with one field after its header.
macro_rules! function_block {
    ($name:ident, $plc:literal, [$($interface:ident),*], $small:literal, $large:literal) => {
        #[derive(AdsType)]
        #[ads_type(name = $plc, function_block, implements($($interface),*), size($small, $large))]
        struct $name {
            last: bool,
        }
    };
    ($name:ident: $base:ident, $plc:literal, [$($interface:ident),*], $small:literal, $large:literal) => {
        #[derive(AdsType)]
        #[ads_type(name = $plc, function_block, implements($($interface),*), size($small, $large))]
        struct $name {
            #[ads_type(extends)]
            base: $base,
            #[ads_type(name = $plc)]
            last: bool,
        }
    };
}

function_block!(None0, "FB_0", [], 8, 16);
function_block!(One, "FB_1", [A], 12, 24);
function_block!(Two, "FB_2", [A, B], 16, 32);
function_block!(Three, "FB_3", [A, B, C], 20, 40);
function_block!(OnlyKid, "FB_Kid", [Kid], 12, 24);
function_block!(KidAndA, "FB_KidAndA", [Kid, A], 16, 32);

function_block!(Other: One, "FB_Other", [B], 20, 40);
function_block!(Same: One, "FB_Same", [A], 16, 32);
function_block!(Both: One, "FB_Both", [B, A], 20, 40);
function_block!(Nothing: Two, "FB_Nothing", [], 20, 40);
function_block!(Grandchild: Nothing, "FB_Grandchild", [A], 24, 48);
function_block!(KidOfA: One, "FB_KidOfA", [Kid], 20, 40);
function_block!(AOfKid: OnlyKid, "FB_AOfKid", [A], 20, 40);

/// The size, where the last field starts, and the interfaces. A PLC sends those of the base first.
fn header<T: AdsType>(types: &mut AdsTypeSet) -> Result<(u32, u32, Vec<String>)> {
    let info = types.add::<T>()?;
    let last = info.field_infos().last().map_or(0, |field| field.offset());
    let interfaces = info
        .attributes()
        .iter()
        .filter(|attribute| attribute.name() == "TcImplements")
        .map(|attribute| attribute.value().to_string())
        .collect();
    Ok((info.size(), last, interfaces))
}

#[test]
fn the_header_has_a_pointer_for_each_interface() -> Result {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let types = &mut types;
    let one = |names: &str| vec![names.to_string()];

    assert_eq!(header::<None0>(types)?, (16, 8, vec![]));
    assert_eq!(header::<One>(types)?, (24, 16, one("I_A")));
    assert_eq!(header::<Two>(types)?, (32, 24, one("I_A;I_B")));
    assert_eq!(header::<Three>(types)?, (40, 32, one("I_A;I_B;I_C")));
    assert_eq!(header::<OnlyKid>(types)?, (24, 16, one("I_Kid")));
    assert_eq!(header::<KidAndA>(types)?, (32, 24, one("I_Kid;I_A")));
    Ok(())
}

#[test]
fn an_interface_of_the_base_needs_no_second_pointer() -> Result {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let types = &mut types;
    let one = |names: &str| vec![names.to_string()];

    assert_eq!(header::<Other>(types)?, (40, 32, one("I_A;I_B")));
    assert_eq!(header::<Same>(types)?, (32, 24, one("I_A")));
    assert_eq!(header::<Both>(types)?, (40, 32, one("I_A;I_B")));
    assert_eq!(header::<Nothing>(types)?, (40, 32, one("I_A;I_B")));
    assert_eq!(header::<Grandchild>(types)?, (48, 40, one("I_A;I_B")));
    // An interface that extends another one is not the same
    assert_eq!(header::<KidOfA>(types)?, (40, 32, one("I_A;I_Kid")));
    assert_eq!(header::<AOfKid>(types)?, (40, 32, one("I_Kid;I_A")));
    Ok(())
}

#[test]
fn the_sizes_follow_from_the_pointer_size() -> Result {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X86_4024);
    let types = &mut types;
    assert_eq!(header::<Three>(types)?.0, 20);
    assert_eq!(header::<Same>(types)?.0, 16);
    assert_eq!(header::<Grandchild>(types)?.0, 24);
    Ok(())
}

#[test]
fn an_imported_base_keeps_its_interfaces() -> Result {
    let mut plc = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    plc.add::<Nothing>()?;
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    types.import(&plc.to_vec())?;

    // `FB_Nothing` has `I_A` from its own base
    assert_eq!(header::<Grandchild>(&mut types)?.1, 40);
    Ok(())
}
