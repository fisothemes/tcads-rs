//! What you can do with derived types.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use tcads_core::{
    AdsDescribeError, AdsMethods, AdsMethodsFormatter, AdsStringEncoding, AdsSymbolSet, AdsTypeSet,
    AdsTypeTarget, IndexGroup,
};
use tcads_derive::AdsType;
use tcads_serde::{AdsTypeCache, TypeProvider};

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

#[derive(AdsType, Serialize, Deserialize, Debug, PartialEq, Default)]
struct Motor {
    speed: f64,
    #[ads_type(as = WORD)]
    status: u16,
    #[ads_type(string = 10)]
    name: String,
}

#[derive(AdsType, Serialize, Deserialize, Debug, PartialEq, Default)]
struct Machine {
    on: bool,
    #[ads_type(bounds = 1..=2)]
    motors: [Motor; 2],
    #[ads_type(as = BIT)]
    first: bool,
    #[ads_type(as = BIT)]
    second: bool,
    #[ads_type(as = __XINT)]
    counter: i64,
    #[ads_type(skip)]
    #[serde(skip)]
    only_in_rust: Vec<u8>,
}

/// An element of a linked list.
#[derive(AdsType)]
struct Node {
    value: i16,
    #[ads_type(as = PointerTo<Node>)]
    next: u64,
}

#[derive(AdsType)]
struct List {
    #[ads_type(as = PointerTo<Node>)]
    first: u64,
}

fn both() -> [AdsTypeSet; 2] {
    [AdsTypeTarget::X64_4026, AdsTypeTarget::X86_4024].map(AdsTypeSet::new)
}

#[test]
fn values_become_bytes_and_back() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let motor = |speed, name: &str| Motor {
        speed,
        status: 3,
        name: name.into(),
    };
    let machine = Machine {
        on: true,
        motors: [motor(1.5, "left"), motor(-2.0, "right")],
        second: true,
        counter: -7,
        ..Default::default()
    };
    for mut types in both() {
        types.add::<Machine>()?;
        let mut cache = AdsTypeCache::new(types.target().pointer_size());
        cache.insert_all(types);
        let info = cache.get_type_info("Machine").unwrap();

        let bytes = tcads_serde::to_vec(&machine, info, &cache)?;
        assert_eq!(bytes.len(), info.size() as usize);
        let read: Machine = tcads_serde::from_bytes(&bytes, info, &cache)?;
        assert_eq!(read, machine);
    }
    Ok(())
}

/// The pointer and its target need each other, so it matters which one comes first.
#[test]
fn a_type_can_point_to_itself() -> Result {
    for (mut one, mut other) in both().into_iter().zip(both()) {
        one.add::<Node>()?;
        one.add::<List>()?;
        other.add::<List>()?;
        assert_eq!(one.to_vec(), other.to_vec());

        let pointer = one.get("POINTER TO Node").unwrap();
        assert_eq!(pointer.type_name(), "Node");
    }
    Ok(())
}

mod other {
    #[derive(tcads_derive::AdsType)]
    pub struct Motor {
        speed: f32,
    }

    /// An element of a linked list.
    #[derive(tcads_derive::AdsType)]
    #[ads_type(name = "Node")]
    pub struct SameNode {
        value: i16,
        #[ads_type(as = PointerTo<super::Node>)]
        next: u64,
    }
}

#[test]
fn two_rust_types_with_one_plc_name() -> Result {
    for mut types in both() {
        types.add::<Machine>()?;
        types.add::<Node>()?;
        let before = types.to_vec();

        let error = types.add::<other::Motor>().unwrap_err();
        assert_eq!(
            error,
            AdsDescribeError::DifferentTypes {
                name: "Motor".into()
            }
        );
        types.add::<other::SameNode>()?;
        assert_eq!(types.to_vec(), before);
    }
    Ok(())
}

#[test]
fn guids_stay_the_same_until_the_type_changes() -> Result {
    let guid = |name: &str, field: &str| -> Result<_> {
        let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        let info = types.add_with(name, |f| f.structure().field::<Motor>(field).finish())?;
        Ok(info.guid().cloned())
    };
    assert_eq!(guid("A", "a")?, guid("A", "a")?);
    assert_ne!(guid("A", "a")?, guid("A", "b")?);
    assert_ne!(guid("A", "a")?, guid("B", "a")?);

    #[derive(AdsType)]
    #[ads_type(guid = "6ba7b810-9dad-11d1-80b4-00c04fd430c8")]
    struct Known {
        a: i16,
    }
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let known = types.add::<Known>()?.guid().cloned().unwrap();
    assert_eq!(
        known.swap_fields().to_string(),
        "6ba7b810-9dad-11d1-80b4-00c04fd430c8"
    );
    Ok(())
}

#[derive(AdsType)]
struct Pair<T> {
    first: T,
    second: T,
}

#[test]
fn generic_types_need_a_different_name_for_each_use() -> Result {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    assert_eq!(types.add::<Pair<i16>>()?.size(), 4);
    assert!(types.add::<Pair<f64>>().is_err());
    Ok(())
}

#[derive(AdsType)]
#[ads_type(name = "I_Drive", interface)]
struct Drive;

#[derive(AdsType)]
#[ads_type(name = "FB_Base", function_block)]
struct FbBase {
    count: i32,
}

#[derive(AdsType)]
#[ads_type(
    name = "FB_Drive",
    function_block,
    methods,
    implements(Drive),
    size(32, 40)
)]
struct FbDrive {
    #[ads_type(extends)]
    base: FbBase,
    speed: f64,
    #[ads_type(hidden)]
    internal: i16,
    #[ads_type(shared)]
    total: i32,
    #[ads_type(persistent)]
    kept: i16,
}

impl AdsMethods for FbDrive {
    fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
        f.method("Start")
            .input::<f64>("fSpeed")
            .output_named("nStatus", "WORD")
            .returns_named("HRESULT");
        f.method("Stop");
    }
}

#[test]
fn function_blocks() -> Result {
    for mut types in both() {
        let pointer = u32::from(types.target().pointer_size());
        let drive = types.add::<FbDrive>()?;
        let fields: Vec<_> = drive
            .field_infos()
            .iter()
            .map(|field| (field.name(), field.offset()))
            .collect();
        let speed = if pointer == 4 { 16 } else { 24 };
        let expected = [
            ("count", pointer),
            ("speed", speed),
            ("total", u32::MAX),
            ("kept", speed + 10),
        ];
        assert_eq!(fields, expected);

        let methods = drive.method_infos();
        assert_eq!(methods.len(), 2);
        assert_eq!(methods[0].name(), "Start");
        assert_eq!(methods[0].parameters().len(), 2);
        assert!(types.get("HRESULT").is_some());
    }
    Ok(())
}

#[test]
fn a_variable_list_is_added_completely_or_not_at_all() -> Result {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let mut symbols = AdsSymbolSet::new();
    let error = symbols.add_list::<Machine>(&mut types, "GVL").unwrap_err();
    assert!(matches!(error, AdsDescribeError::InvalidVariable { .. })); // A variable cannot be a BIT
    assert!(symbols.is_empty());

    symbols.add_list::<List>(&mut types, "GVL")?;
    assert!(symbols.get("GVL.first").is_some());
    assert!(types.get("List").is_none(), "the list itself is not a type");
    Ok(())
}

#[derive(AdsType)]
struct Speeds([Motor; 2]);

#[derive(AdsType)]
struct Globals {
    count: i16,
    #[ads_type(bounds(0..=1, 5..=7))]
    machines: [[Machine; 3]; 2],
    speeds: Speeds,
}

#[test]
fn parts_of_variables() -> Result {
    for mut types in both() {
        let mut symbols = AdsSymbolSet::new();
        symbols.add::<bool>(&mut types, "MAIN.on")?;
        symbols.add_list::<Globals>(&mut types, "GVL")?;
        symbols.add::<List>(&mut types, "MAIN.list")?;

        let machine = types.get("Machine").unwrap().clone();
        let motor = types.get("Motor").unwrap().size();
        let motors = machine.field_infos()[1].offset();
        let start = |name| symbols.get(name).unwrap().info().index_offset().as_u32();
        let find = |path| {
            symbols
                .find(&types, path)
                .map(|symbol| symbol.info().clone())
        };

        // Upper and lower case do not matter
        let speed = find("gvl.Machines[1, 6].MOTORS[2].speed").unwrap();
        let expected = start("GVL.machines") + 4 * machine.size() + motors + motor;
        assert_eq!(speed.index_offset().as_u32(), expected);
        assert_eq!(speed.index_group(), IndexGroup::PLC_DATA_BYTES);
        assert_eq!(speed.type_name(), "LREAL");

        let status = find("GVL.speeds[1].status").unwrap();
        let expected = start("GVL.speeds") + motor + 8;
        assert_eq!(status.index_offset().as_u32(), expected);

        let second = find("GVL.machines[0,5].second").unwrap();
        let expected = start("GVL.machines") * 8 + machine.field_infos()[3].offset();
        assert_eq!(second.index_offset().as_u32(), expected);
        assert_eq!(second.index_group(), IndexGroup::PLC_DATA_BITS);

        for path in [
            "GVL",
            "GVL.machines[2,5]",
            "GVL.machines[0,4]",
            "GVL.machines[0]",
            "GVL.machines[0,5",
            "GVL.machines[0,5]on",
            "GVL.count.x",
            "GVL.count[0]",
            "GVL.nothing",
            "MAIN.list.first.value",
            "",
        ] {
            assert_eq!(find(path), None, "{path}");
        }
        assert!(symbols.memory_size() > machine.size() as usize * 6);
    }
    Ok(())
}

#[test]
fn texts_that_the_encoding_does_not_have() {
    #[derive(AdsType)]
    struct Text {
        /// 温度
        value: i16,
    }
    assert!(
        AdsTypeSet::new(AdsTypeTarget::X64_4026)
            .add::<Text>()
            .is_ok()
    );

    let target = AdsTypeTarget::X64_4026.with_encoding(AdsStringEncoding::Windows1252);
    let mut types = AdsTypeSet::new(target);
    let error = types.add::<Text>().unwrap_err();
    assert!(matches!(error, AdsDescribeError::InvalidText { .. }));
    assert!(types.is_empty());
}
