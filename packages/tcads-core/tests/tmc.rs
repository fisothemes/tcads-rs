//! Loads a small `.tmc` file. Its format is the one of TwinCAT, and the expected values follow from what real
//! PLCs sent for their own files.

use tcads_core::{
    AdsDescribeError, AdsMethodParamFlags as Flags, AdsSymbolSet, AdsTmcError, AdsTmcFile,
    AdsTypeId, AdsTypeInfo, AdsTypeSet, AdsTypeTarget, IndexGroup,
};

const CONVEYOR: &str = include_str!("data/conveyor.xml");
const SHARED: &str = include_str!("data/shared.xml");

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn load(text: &str) -> std::result::Result<(AdsTypeSet, AdsSymbolSet), AdsTmcError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let mut symbols = AdsSymbolSet::new();
    AdsTmcFile::parse(text)?.add_symbols(&mut types, &mut symbols)?;
    Ok((types, symbols))
}

fn attributes(info: &AdsTypeInfo) -> Vec<(&str, &str)> {
    let attributes = info.attributes().iter();
    attributes
        .map(|attribute| (attribute.name(), attribute.value()))
        .collect()
}

#[test]
fn variables_keep_their_addresses() -> Result {
    let (types, symbols) = load(CONVEYOR)?;
    let at = |path: &str| {
        let info = symbols.find(&types, path);
        let info = info.unwrap_or_else(|| panic!("there is no {path}"));
        (
            info.index_group(),
            info.index_offset().as_u32(),
            info.type_name().to_string(),
        )
    };
    let expect = |group, offset, name: &str| (group, offset, name.to_string());
    const DATA: IndexGroup = IndexGroup::PLC_DATA_BYTES;
    const OUTPUT: IndexGroup = IndexGroup::IO_IMAGE_OUTPUT_BYTES;

    assert_eq!(
        at("gvl.nsensor"),
        expect(IndexGroup::IO_IMAGE_INPUT_BYTES, 128002, "WORD")
    );
    assert_eq!(at("GVL.stOut"), expect(OUTPUT, 256000, "ST_Motor"));
    // A part is in the same area
    assert_eq!(at("GVL.stOut.fSpeed"), expect(OUTPUT, 256008, "LREAL"));
    // In bits
    assert_eq!(
        at("GVL.bMarker"),
        expect(IndexGroup::PLC_MEMORY_BITS, 811, "BOOL")
    );
    assert_eq!(
        at("MAIN.nHours"),
        expect(IndexGroup::PLC_RETAIN_BYTES, 40, "UDINT")
    );
    assert_eq!(at("MAIN.fbDrive"), expect(DATA, 384000, "FB_Drive"));
    assert_eq!(at("MAIN.fbDrive.nTotal"), expect(DATA, 384016, "DINT"));
    assert_eq!(
        at("MAIN.arNested"),
        expect(
            DATA,
            384048,
            "ARRAY [0..1] OF ARRAY [0..1,1..2] OF POINTER TO INT"
        )
    );
    assert_eq!(at("MAIN.arTasks[2]"), expect(DATA, 384036, "OTCID"));

    // It has no data, so a PLC does not list it
    assert!(symbols.get("MAIN.stEmpty").is_none());
    assert_eq!(symbols.len(), 7);

    for (area, size) in [
        (DATA, 384112),
        (IndexGroup::IO_IMAGE_INPUT_BYTES, 128004),
        (OUTPUT, 256040),
        (IndexGroup::PLC_MEMORY_BYTES, 102),
        (IndexGroup::PLC_RETAIN_BYTES, 44),
        (IndexGroup::SYMBOL_UPLOAD, 0),
    ] {
        assert_eq!(symbols.memory_size_of(area), size, "{area:?}");
    }
    assert_eq!(symbols.memory_size(), 384112);

    let drive = symbols.get("MAIN.fbDrive").ok_or("no drive")?;
    assert_eq!(drive.comment(), "The first\r\ndrive");
    let names: Vec<_> = drive.attributes().iter().map(|a| a.name()).collect();
    assert_eq!(names, ["unit"]);
    Ok(())
}

#[test]
fn own_variables_go_behind_the_loaded_ones() -> Result {
    let (mut types, mut symbols) = load(CONVEYOR)?;
    symbols.add::<i32>(&mut types, "Simulation.nStep")?;
    let step = symbols.get("Simulation.nStep").ok_or("no step")?;
    assert_eq!(step.index_group(), IndexGroup::PLC_DATA_BYTES);
    assert_eq!(step.index_offset().as_u32(), 384112);
    Ok(())
}

#[test]
fn structs_enums_and_other_names() -> Result {
    let (types, _) = load(CONVEYOR)?;
    let motor = types.get("ST_Motor").ok_or("no motor")?;
    assert_eq!(motor.size(), 40);
    assert_eq!(motor.comment(), " A motor of the <conveyor> ");
    let fields: Vec<_> = motor
        .field_infos()
        .iter()
        .map(|field| (field.name(), field.type_name(), field.offset()))
        .collect();
    assert_eq!(
        fields,
        [
            ("bRunning", "BOOL", 0),
            ("fSpeed", "LREAL", 8),
            ("pNext", "POINTER TO ST_Motor", 16),
            ("pAll", "POINTER TO ARRAY [1..4] OF ST_Motor", 24),
            ("eState", "Conveyor.E_State", 32),
        ]
    );
    let speed = &motor.field_infos()[1];
    assert_eq!(speed.comment(), "In mm/s");
    assert!(speed.flags().is_persistent());
    assert_eq!(speed.attributes().len(), 1);

    let state = types.get("Conveyor.E_State").ok_or("no state")?;
    assert_eq!(state.type_id(), AdsTypeId::Int16);
    assert_eq!(attributes(state), [("qualified_only", "")]);
    let running = &state.enum_infos()[1];
    assert_eq!(running.name(), "Running");
    assert_eq!(running.value(), [0x10, 0]);

    // Nothing uses these
    assert!(types.get("T_Row").is_none());
    let mut types = types;
    AdsTmcFile::parse(CONVEYOR)?.add_types(&mut types)?;
    let row = types.get("T_Row").ok_or("no row")?;
    assert_eq!(row.size(), 6);
    assert_eq!(row.array_infos()[0].lower_bound(), -1);
    let range = types.get("UDINT (0..4000000000)").ok_or("no range")?;
    assert_eq!(
        attributes(range),
        [("LowerBorder", "0"), ("UpperBorder", "-294967296")]
    );
    Ok(())
}

#[test]
fn function_blocks_have_the_methods_of_their_base() -> Result {
    let (types, _) = load(CONVEYOR)?;
    let drive = types.get("FB_Drive").ok_or("no drive")?;
    assert_eq!(
        attributes(drive),
        [
            ("PouType", "FunctionBlock"),
            ("area", "north"),
            ("TcExtends", "FB_Base"),
            ("TcImplements", "I_Drive"),
        ]
    );
    let methods: Vec<_> = drive
        .method_infos()
        .iter()
        .map(|method| {
            let returns = method.return_type().map_or("", |returns| returns.name());
            (method.name(), method.vtable_index(), returns)
        })
        .collect();
    // `Stop` replaces the one of the base
    assert_eq!(
        methods,
        [("Reset", 9, ""), ("Sum", 12, "DINT"), ("Stop", 8, "BOOL")]
    );

    let params: Vec<_> = drive.method_infos()[1]
        .parameters()
        .iter()
        .map(|param| (param.name(), param.type_name(), param.size(), param.flags()))
        .collect();
    let values = Flags::BY_REF;
    assert_eq!(
        params,
        [
            ("nCount", "UDINT", 4, Flags::IN),
            ("pList", "POINTER TO DINT", 4, Flags::IN | values),
            ("pOther", "POINTER TO INT", 2, Flags::OUT | values),
            (
                "stMotor",
                "REFERENCE TO ST_Motor",
                40,
                Flags::IN | Flags::OUT | values
            ),
            ("bOk", "BOOL", 1, Flags::OUT),
        ]
    );
    let lengths: Vec<_> = drive.method_infos()[1]
        .parameters()
        .iter()
        .map(|param| param.dynamic_length_param_index())
        .collect();
    // TwinCAT ignores a length that does not exist
    assert_eq!(lengths, [None, Some(0), None, None, None]);

    // The method of the interface returns the interface itself
    let interface = types.get("I_Drive").ok_or("no interface")?;
    assert_eq!(interface.size(), 8);
    assert_eq!(interface.method_infos()[0].name(), "Leader");
    Ok(())
}

#[test]
fn shared_types_are_found_by_their_guid() -> Result {
    let file = AdsTmcFile::parse(CONVEYOR)?;
    assert_eq!(file.unknown_types(), ["OTCID", "ST_Empty"]);
    let (types, _) = load(CONVEYOR)?;
    // Clients can still read its bytes
    assert_eq!(types.get("OTCID").ok_or("no OTCID")?.type_name(), "DWORD");

    let file = file.with_shared_types(AdsTmcFile::parse(SHARED)?);
    assert_eq!(file.unknown_types(), ["ST_Empty"]);
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let mut symbols = AdsSymbolSet::new();
    assert_eq!(file.add_symbols(&mut types, &mut symbols)?, 7);
    let id = types.get("Shared.OTCID").ok_or("no OTCID")?;
    assert_eq!((id.type_name(), id.type_id()), ("UDINT", AdsTypeId::UInt32));
    file.add_types(&mut types)?;
    assert!(types.get("ST_NotUsed").is_none());

    // A struct without offsets is placed as usual
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    AdsTmcFile::parse(SHARED)?.add_types(&mut types)?;
    assert_eq!(types.get("ST_NotUsed").ok_or("missing")?.size(), 1);
    Ok(())
}

#[test]
fn the_target_has_to_fit() -> Result {
    let file = AdsTmcFile::parse(CONVEYOR)?;
    let mut types = AdsTypeSet::new(AdsTypeTarget::X86_4024);
    let wrong = AdsTmcError::WrongPlatform {
        platform: "TwinCAT RT (x64)".into(),
        pointer_size: 4,
    };
    assert_eq!(file.add_types(&mut types), Err(wrong.clone()));
    let result = file.add_symbols(&mut types, &mut AdsSymbolSet::new());
    assert_eq!(result, Err(wrong));
    Ok(())
}

#[test]
fn nothing_changes_if_it_fails() -> Result {
    // The set already has another type with the name
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    types.add_with("ST_Motor", |f| f.structure().field::<u8>("n").finish())?;
    let before = types.to_vec();
    let mut symbols = AdsSymbolSet::new();
    let file = AdsTmcFile::parse(CONVEYOR)?;
    let different = AdsDescribeError::DifferentTypes {
        name: "ST_Motor".into(),
    };
    assert_eq!(
        file.add_symbols(&mut types, &mut symbols),
        Err(different.into())
    );
    assert_eq!(types.to_vec(), before);
    assert!(symbols.is_empty());

    let (mut types, mut symbols) = load(CONVEYOR)?;
    assert_eq!(
        file.add_symbols(&mut types, &mut symbols),
        Err(AdsTmcError::NotEmpty)
    );
    Ok(())
}

#[test]
fn files_that_are_not_from_one_plc() {
    let not_one_plc = |text: &str| matches!(load(text), Err(AdsTmcError::NotOnePlc { .. }));
    assert!(not_one_plc(SHARED));
    assert!(not_one_plc(
        &CONVEYOR.replace("TComPlcObjDef", "TComObject")
    ));
    assert!(not_one_plc(&CONVEYOR.replace("MArea", "Standard")));
    assert!(not_one_plc(&CONVEYOR.replace(
        "<Modules>",
        "<Modules><Module TcSmClass=\"TComPlcObjDef\"/>"
    )));
}

#[test]
fn errors_name_the_line() {
    let line = |text: &str| match AdsTmcFile::parse(text) {
        Err(AdsTmcError::InvalidEntry { line, .. }) => line,
        other => panic!("{other:?}"),
    };
    let broken = CONVEYOR.replace("<BitOffs>811<", "<BitOffs>here<");
    let expected = 1 + broken
        .lines()
        .position(|line| line.contains(">here<"))
        .unwrap();
    assert_eq!(line(&broken), expected as u32);
    assert_eq!(line("<Project/>"), 1);
    assert!(matches!(
        AdsTmcFile::parse("no XML"),
        Err(AdsTmcError::InvalidXml { .. })
    ));
}

/// A broken file gives an error or a strange result, but never stops the program.
#[test]
fn broken_files_do_not_panic() {
    let check = |text: &str| {
        if let Ok(file) = AdsTmcFile::parse(text) {
            for target in [AdsTypeTarget::X64_4026, AdsTypeTarget::X86_4024] {
                let _ = file.unknown_types();
                let mut types = AdsTypeSet::new(target);
                let _ = file.add_types(&mut types);
                let _ = file.add_symbols(&mut types, &mut AdsSymbolSet::new());
            }
        }
    };
    let lines: Vec<&str> = CONVEYOR.lines().collect();
    for at in 0..lines.len() {
        let line = lines[at];
        let mut variants = vec![String::new(), format!("{line}{line}")];
        if let (Some(start), Some(end)) = (line.find('>'), line.rfind('<'))
            && start < end
        {
            for value in [
                "",
                "-1",
                "0",
                "4294967295",
                "ST_Motor",
                "FB_Drive",
                "é (1..0)",
            ] {
                variants.push(format!("{}{value}{}", &line[..=start], &line[end..]));
            }
        }
        for variant in variants {
            let mut changed = lines.clone();
            changed[at] = &variant;
            check(&changed.join("\n"));
        }
    }
}

/// Types that lead back to themselves, or go deeper than any real ones.
#[test]
fn endless_types_are_errors() {
    let file = |types: &str| {
        let text = format!("<TcModuleClass><DataTypes>{types}</DataTypes></TcModuleClass>");
        let mut set = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        AdsTmcFile::parse(&text)?.add_types(&mut set)
    };
    let alias = |name: &str, base: &str| {
        format!("<DataType><Name>{name}</Name><BaseType>{base}</BaseType></DataType>")
    };
    assert!(file(&(alias("A", "B") + &alias("B", "A"))).is_err());
    assert!(file(&alias("A", "A")).is_err());

    let chain: String = (0..5000)
        .map(|i| alias(&format!("T{i}"), &format!("T{}", i + 1)))
        .collect();
    assert!(file(&chain).is_err());

    let pointers = alias("A", "INT").replace("<BaseType>", "<BaseType PointerTo=\"4000000\">");
    assert!(file(&pointers).is_err());
}
