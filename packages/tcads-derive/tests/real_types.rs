//! Compares our types with the ones that real PLCs sent.
//!
//! `plc/x64_4026.types` is from TwinCAT 3.1.4026 on a 64-bit computer, and `plc/x86_4024.types` from TwinCAT
//! 3.1.4024 on Windows CE. The comments below show the PLC code. They start with `//`, because `///` would
//! become a comment of the PLC type.

#![allow(dead_code)]

use tcads_core::{
    AdsDescribeError, AdsMethods, AdsMethodsFormatter, AdsTypeFlags, AdsTypeInfo, AdsTypeSet,
    AdsTypeTarget,
};
use tcads_derive::AdsType;

// `a : LREAL; b : BYTE;`
#[derive(AdsType)]
#[ads_type(name = "ST_Tail", size = 16)]
struct Tail {
    a: f64,
    #[ads_type(as = BYTE)]
    b: u8,
}

// `{attribute 'pack_mode' := '1'}`
#[derive(AdsType)]
#[ads_type(name = "ST_Pack1", pack = 1, size = 18)]
struct Pack1 {
    #[ads_type(as = BYTE)]
    a: u8,
    b: f64,
    #[ads_type(as = BYTE)]
    c: u8,
    d: i16,
    #[ads_type(as = BYTE)]
    e: u8,
    f: i32,
    #[ads_type(as = BYTE)]
    g: u8,
}

// `TYPE ST_Kid EXTENDS ST_Tail`
#[derive(AdsType)]
#[ads_type(name = "ST_Kid", size = 24)]
struct Kid {
    #[ads_type(extends)]
    base: Tail,
    #[ads_type(as = BYTE)]
    c: u8,
    d: i32,
}

#[derive(AdsType)]
#[ads_type(name = "ST_BitMix", size = 6)]
struct BitMix {
    #[ads_type(as = BIT)]
    x0: bool,
    #[ads_type(as = BIT)]
    x1: bool,
    n: i16,
    #[ads_type(as = BIT)]
    x2: bool,
    #[ads_type(as = BIT)]
    x3: bool,
    #[ads_type(as = BIT)]
    x4: bool,
    #[ads_type(as = BIT)]
    x5: bool,
    #[ads_type(as = BIT)]
    x6: bool,
    #[ads_type(as = BIT)]
    x7: bool,
    #[ads_type(as = BIT)]
    x8: bool,
    #[ads_type(as = BIT)]
    x9: bool,
    #[ads_type(as = BIT)]
    x10: bool,
}

/// An enum with comments
#[derive(AdsType)]
#[ads_type(name = "E_Comment")]
#[ads_type(attribute("qualified_only"), attribute("strict"))]
#[ads_type(attribute("to_string"), attribute("generate_implicit_init_function"))]
#[repr(i16)]
enum Comment {
    /// Nothing yet
    None = 0,
    Plain = 1,
    /// over 90 °C
    Hot = 2,
    #[ads_type(attribute("unit", "°C"), attribute("after", "found"))]
    Cold = 3,
}

// `TYPE U_Mix : UNION`
#[derive(AdsType)]
#[ads_type(name = "U_Mix", union, size = 16)]
struct Mix {
    a: f64,
    #[ads_type(as = [BYTE; 11])]
    b: [u8; 11],
    tail: Tail,
}

// `TYPE T_Array : ARRAY [-2..2] OF INT;`
#[derive(AdsType)]
#[ads_type(name = "T_Array", size = 10)]
struct Array(#[ads_type(bounds = -2..=2)] [i16; 5]);

// `TYPE T_Neg : INT (-5..5);`
#[derive(AdsType)]
#[ads_type(name = "T_Neg")]
struct Neg(#[ads_type(range = -5..=5)] i16);

// `TYPE T_Ptr : POINTER TO INT;`
#[derive(AdsType)]
#[ads_type(name = "T_Ptr", size(4, 8))]
struct Pointer(#[ads_type(as = PointerTo<i16>)] u64);

#[derive(AdsType)]
#[ads_type(name = "I_Thing", interface)]
struct Thing;

#[derive(AdsType)]
#[ads_type(name = "ITcUnknown", tcom_interface)]
#[ads_type(guid = "00000001-0000-0000-e000-000000000064")]
struct TcUnknown;

#[derive(AdsType)]
#[ads_type(name = "ST_HasInterface", size(8, 16))]
struct HasInterface {
    i: Thing,
    u: TcUnknown,
}

#[derive(AdsType)]
#[ads_type(name = "FB_Empty", function_block, size(4, 8))]
struct FbEmpty;

// `{attribute 'TcRpcEnable'} METHOD Ping : BOOL`
#[derive(AdsType)]
#[ads_type(name = "FB_OnlyMethod", function_block, methods)]
struct FbOnlyMethod;

impl AdsMethods for FbOnlyMethod {
    fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
        f.method("Ping").returns::<bool>();
    }
}

#[derive(AdsType)]
struct Others {
    #[ads_type(bounds(0..=1, 1..=3))]
    array: [[Tail; 3]; 2],
}

/// Compares every type of the PLC, byte by byte, apart from two things that we cannot know: the GUIDs of
/// own types, and a flag which says that something persistent uses the type.
fn compare(types: &AdsTypeSet, real: &[u8]) {
    let encoding = types.target().encoding();
    let mut rest = real;
    while !rest.is_empty() {
        let (info, length) = AdsTypeInfo::try_from_slice(rest, encoding).unwrap();
        let (theirs, others) = rest.split_at(length);
        rest = others;

        let name = info.name();
        let ours = types.get(name).unwrap_or_else(|| panic!("no {name}"));
        let mut bytes = ours.to_vec(encoding);
        assert_eq!(
            info.to_vec(encoding),
            theirs,
            "{name} read and written again"
        );
        let mut theirs = theirs.to_vec();
        assert_eq!(bytes.len(), theirs.len(), "length of {name}");

        for entry in [&mut bytes, &mut theirs] {
            let flags = AdsTypeFlags::from_bytes(entry[28..32].try_into().unwrap());
            let flags = flags - AdsTypeFlags::PERSISTENT_DATATYPE;
            entry[28..32].copy_from_slice(&flags.to_bytes());
        }
        let fields = ours.field_infos().iter().zip(info.field_infos());
        let guids = fields.map(|(ours, theirs)| (ours.guid(), theirs.guid()));
        for (ours, real) in guids.chain([(ours.guid(), info.guid())]) {
            let (ours, real) = (ours.unwrap().as_bytes(), real.unwrap().as_bytes());
            for at in 0..bytes.len() - 15 {
                if bytes[at..at + 16] == ours[..] && theirs[at..at + 16] == real[..] {
                    bytes[at..at + 16].copy_from_slice(real);
                }
            }
        }
        assert_eq!(bytes, theirs, "content of {name}");
    }
}

#[test]
fn twincat_4026_on_64_bit() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    types.add::<Kid>()?;
    types.add::<Pack1>()?;
    types.add::<BitMix>()?;
    types.add::<Comment>()?;
    types.add::<Mix>()?;
    types.add::<Array>()?;
    types.add::<Neg>()?;
    types.add::<HasInterface>()?;
    types.add::<FbOnlyMethod>()?;
    types.add::<Others>()?;
    types.add_named("PVOID")?;
    types.add_named("POINTER TO INT")?;
    types.add_named("LDATE")?;
    compare(&types, include_bytes!("plc/x64_4026.types"));
    Ok(())
}

#[test]
fn twincat_4024_on_32_bit() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X86_4024);
    types.add::<HasInterface>()?;
    types.add::<Pointer>()?;
    types.add::<FbEmpty>()?;
    types.add_named("PVOID")?;
    types.add_named("LTIME")?;
    compare(&types, include_bytes!("plc/x86_4024.types"));
    Ok(())
}

/// TwinCAT makes the GUIDs of built-in types and pointers in a way that we know.
#[test]
fn known_guids_are_the_same() -> Result<(), AdsDescribeError> {
    for (target, real) in [
        (
            AdsTypeTarget::X64_4026,
            &include_bytes!("plc/x64_4026.types")[..],
        ),
        (
            AdsTypeTarget::X86_4024,
            &include_bytes!("plc/x86_4024.types")[..],
        ),
    ] {
        let mut imported = AdsTypeSet::new(target);
        imported.import(real)?;
        for name in ["PVOID", "POINTER TO INT"] {
            let mut types = AdsTypeSet::new(target);
            let ours = types.add_named(name)?;
            assert_eq!(ours.guid(), imported.get(name).unwrap().guid(), "{name}");
        }
    }
    Ok(())
}
