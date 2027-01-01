//! Compares the methods that `ads_methods` describes with the ones that real PLCs sent.
//!
//! `plc/methods_x64_4026.types` is from TwinCAT 3.1.4026 on RT Linux, and `plc/methods_x86_4024.types` from
//! TwinCAT 3.1.4024 on Windows CE. Both have the same PLC program.

#![allow(dead_code, non_snake_case, unused_variables)]

use tcads_core::{
    AdsDescribeError, AdsMethodInfo, AdsMethodParamInfo, AdsMethods, AdsMethodsFormatter,
    AdsTypeSet, AdsTypeTarget,
};
use tcads_derive::{AdsType, ads_methods};

type Result<T = ()> = std::result::Result<T, AdsDescribeError>;

#[derive(AdsType)]
#[ads_type(name = "ST_Inner", size = 24)]
struct Inner {
    value: f64,
    on: bool,
    #[ads_type(string = 7)]
    name: String,
}

#[derive(AdsType)]
#[ads_type(name = "ST_Ptr", size(8, 16))]
struct WithPointer {
    count: u32,
    #[ads_type(as = PointerTo<i32>)]
    data: u64,
}

#[derive(AdsType)]
#[ads_type(name = "ST_Row", size = 12)]
struct RowStruct {
    values: [i32; 3],
}

#[derive(AdsType)]
#[ads_type(name = "ST_Grid", size = 16)]
struct Grid {
    id: i32,
    values: [i32; 3],
}

#[derive(AdsType)]
#[ads_type(name = "ST_Param", size = 8)]
struct Param {
    length: u32,
    other: u32,
}

/// `TYPE T_Row : ARRAY [0..2] OF DINT;`
#[derive(AdsType)]
#[ads_type(name = "T_Row", size = 12)]
struct Row([i32; 3]);

#[derive(AdsType)]
#[ads_type(function_block, methods)]
struct Lists;

/// The methods of `FB_Ptr`. If the PLC ignores a wrong `TcRpcLengthIs`, the parameter is only a pointer.
#[ads_methods]
impl Lists {
    fn SumDints(nCount: u32, #[ads_type(length_is = nCount)] pData: &[i32]) -> i32 {
        0
    }
    fn SumLate(#[ads_type(as = PointerTo<i32>)] pData: u64, nCount: u32) -> i32 {
        0
    }
    fn Mixed(nA: i16, nCount: u16, #[ads_type(length_is = nCount)] pData: &[i16], nB: i32) -> i32 {
        0
    }
    fn SumInner(nCount: u32, #[ads_type(length_is = nCount)] pData: &[Inner]) -> f64 {
        0.0
    }
    #[ads_type(returns(string = 20))]
    fn Texts(
        nCount: u32,
        #[ads_type(length_is = nCount, string = 20)] pTexts: &[String],
    ) -> String {
        String::new()
    }
    fn Between(
        nCount: u32,
        nMid: i16,
        #[ads_type(string = 3)] sMid: &str,
        #[ads_type(length_is = nCount)] pData: &[i32],
        nEnd: i32,
    ) -> i32 {
        0
    }
    fn TwoLists(
        nA: u32,
        nB: u32,
        #[ads_type(length_is = nB)] pB: &[i32],
        #[ads_type(length_is = nA)] pA: &[i16],
    ) -> i32 {
        0
    }
    fn SharedLength(
        nCount: u32,
        #[ads_type(length_is = nCount)] pA: &[i32],
        #[ads_type(length_is = nCount)] pB: &[i32],
    ) -> i32 {
        0
    }
    fn InOutLength(nCount: &mut u32, #[ads_type(length_is = nCount)] pData: &[i32]) -> i32 {
        0
    }
    fn Fill(nCount: u32, #[ads_type(length_is = nCount, out)] pOut: &mut [i32]) -> bool {
        true
    }
    fn FillStructs(
        nCount: u32,
        #[ads_type(length_is = nCount, out)] pRows: &mut [RowStruct],
    ) -> bool {
        true
    }
    fn Doubled(nCount: u32, #[ads_type(length_is = nCount)] pIo: &mut [i32]) -> u32 {
        0
    }
    fn StructLength(stParam: &Param, #[ads_type(as = PointerTo<i32>)] pData: u64) -> i32 {
        0
    }
    fn ArrayLength(aLen: [u32; 2], #[ads_type(as = PointerTo<i32>)] pData: u64) -> i32 {
        0
    }
    fn WrongName(nCount: u32, #[ads_type(as = PointerTo<i32>)] pData: u64) -> i32 {
        0
    }
    fn AliasRows(nRows: u32, #[ads_type(length_is = nRows)] pRows: &[Row]) -> i32 {
        0
    }
    fn Structs(nCount: u32, #[ads_type(length_is = nCount)] pData: &[Grid]) -> i32 {
        0
    }
    fn Flat(
        nRows: u32,
        nCols: u32,
        nTotal: u32,
        #[ads_type(length_is = nTotal)] pData: &[i32],
    ) -> i32 {
        0
    }
    fn Nested(
        nRows: u32,
        #[ads_type(length_is = nRows, as = PointerTo<i32>)] ppData: &[u64],
    ) -> u64 {
        0
    }
    fn NestedTwo(
        nRows: u32,
        nCols: u32,
        #[ads_type(length_is = nRows, as = PointerTo<i32>)] ppData: &[u64],
    ) -> u64 {
        0
    }
    fn TwoAttributes(nRows: u32, nCols: u32, #[ads_type(length_is = nRows)] pData: &[i32]) -> i32 {
        0
    }
    fn PlainPointer(#[ads_type(as = PointerTo<i32>)] pData: u64) -> bool {
        true
    }
    fn PointerArray(#[ads_type(as = [PointerTo<i32>; 2])] apData: [u64; 2]) -> u64 {
        0
    }
    fn InStruct(stData: &WithPointer) -> u64 {
        0
    }
}

#[derive(AdsType)]
#[ads_type(function_block, methods)]
struct Others;

/// Methods of `FB_Ptr` that have no good counterpart in Rust.
impl AdsMethods for Others {
    fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
        f.method("SumVoid")
            .input::<u32>("nCount")
            .input_named_with("pData", "PVOID", |p| p.length_is("nCount"))
            .returns::<u32>();
        f.method("RefLength")
            .input_named("nCount", "REFERENCE TO UDINT")
            .input_named_with("pData", "POINTER TO DINT", |p| p.length_is("nCount"))
            .returns::<i32>();
        // `VAR_OUTPUT pOut : POINTER TO DINT;`
        f.method("OutLength")
            .input::<u32>("nMax")
            .output::<u32>("nUsed")
            .output_named_with("pOut", "POINTER TO DINT", |p| p.length_is("nMax"))
            .returns::<i32>();

        // TwinCAT wants an address for a pointer to an array
        f.method("Rows")
            .input::<u32>("nRows")
            .input_named_with("pRows", "POINTER TO ARRAY [0..2] OF DINT", |p| {
                p.length_is("nRows")
            })
            .returns::<i32>();
        f.method("Grids")
            .input::<u32>("nCount")
            .input_named_with("pGrids", "POINTER TO ARRAY [0..1,0..2] OF INT", |p| {
                p.length_is("nCount")
            })
            .returns::<i32>();
        f.method("FillRows")
            .input::<u32>("nRows")
            .input_named_with("pRows", "POINTER TO ARRAY [0..2] OF DINT", |p| {
                p.length_is("nRows").rpc_out()
            })
            .returns::<bool>();
        for name in ["ProductAttribute", "ListAttribute"] {
            f.method(name)
                .input::<u32>("nRows")
                .input::<u32>("nCols")
                .input_named("pData", "POINTER TO DINT")
                .returns::<i32>();
        }
    }
}

#[derive(AdsType)]
#[ads_type(function_block, methods)]
struct Calc {
    calls: u32,
}

/// The methods of `FB_Calc`, and one of `FB_Child`.
#[ads_methods]
impl Calc {
    /// Adds without an overflow
    #[ads_type(skip)]
    fn add(a: i16, b: i16) -> i32 {
        i32::from(a) + i32::from(b)
    }

    // A `///` would become a comment of the PLC
    #[ads_type(name = "AddInts")]
    fn add_ints(&mut self, a: i16, b: i16) -> i32 {
        self.calls += 1;
        Self::add(a, b)
    }

    #[ads_type(name = "Greet", returns(string = 80))]
    fn greet(
        &mut self,
        #[ads_type(name = "sWho", string = 20)] who: &str,
        #[ads_type(name = "nLength", out)] length: &mut i16,
    ) -> String {
        *length = who.len() as i16;
        format!("Hello {who}")
    }

    #[ads_type(name = "Shift")]
    fn shift(
        &self,
        #[ads_type(name = "stIn")] mut inner: Inner,
        #[ads_type(name = "fBy")] by: f64,
    ) -> Inner {
        inner.value += by;
        inner
    }

    #[ads_type(name = "Stats")]
    fn stats(
        &self,
        #[ads_type(name = "aValues", bounds = 1..=4)] values: [f64; 4],
        #[ads_type(name = "fScale")] scale: f32,
        #[ads_type(name = "fSum", out)] sum: &mut f64,
        #[ads_type(name = "fMax", out)] max: &mut f64,
        #[ads_type(name = "nCounter")] counter: &mut i32,
    ) -> bool {
        *counter += 1;
        *sum = values.iter().sum::<f64>() * f64::from(scale);
        true
    }

    #[ads_type(name = "SumBytes")]
    fn sum_bytes(
        &self,
        #[ads_type(name = "nLen")] len: u32,
        #[ads_type(name = "pData", length_is = len, as = BYTE)] data: &[u8],
    ) -> u32 {
        data.iter().take(len as usize).map(|b| u32::from(*b)).sum()
    }

    #[ads_type(name = "ResetCalls")]
    fn reset_calls(&mut self) {
        self.calls = 0;
    }

    /// Wärmt auf
    #[ads_type(name = "Warm", attribute("unit", "°C"), attribute("after", "found"))]
    fn warm(
        &self,
        /// in °C
        #[ads_type(name = "nBy", attribute("unit", "°C"), attribute("after", "found"))]
        by: f32,
    ) -> f32 {
        by
    }
}

/// Everything except the number of the method, which follows from the order in the PLC.
fn content(method: &AdsMethodInfo) -> impl PartialEq + std::fmt::Debug {
    let params: Vec<_> = method.parameters().iter().map(param).collect();
    (
        method.flags(),
        method.comment().to_string(),
        method.attributes().to_vec(),
        method.return_type().cloned(),
        params,
    )
}

fn param(param: &AdsMethodParamInfo) -> impl PartialEq + std::fmt::Debug + use<> {
    // For these, TwinCAT sends a GUID that belongs to none of its types. Nobody knows how it is made.
    let name = param.type_name();
    let is_unknown = ["POINTER TO POINTER TO ", "POINTER TO ARRAY "]
        .iter()
        .any(|start| name.starts_with(start))
        || name.contains("] OF POINTER TO ");
    (
        (param.name().to_string(), name.to_string()),
        (param.size(), param.align_size(), param.type_id()),
        param.flags(),
        param.dynamic_length_param_index(),
        param.comment().to_string(),
        param.attributes().to_vec(),
        (!is_unknown).then(|| param.guid().clone()),
    )
}

#[test]
fn methods_are_the_same_as_in_a_plc() -> Result {
    for (target, real) in [
        (
            AdsTypeTarget::X64_4026,
            &include_bytes!("plc/methods_x64_4026.types")[..],
        ),
        (
            AdsTypeTarget::X86_4024,
            &include_bytes!("plc/methods_x86_4024.types")[..],
        ),
    ] {
        // With the types of the PLC, their GUIDs are the same too
        let mut types = AdsTypeSet::new(target);
        types.import(real)?;
        types.add::<Lists>()?;
        types.add::<Others>()?;
        types.add::<Calc>()?;

        let method = |blocks: &[&str], name: &str| {
            let mut methods = blocks
                .iter()
                .flat_map(|block| types.get(block).unwrap().method_infos());
            let method = methods.find(|method| method.name() == name);
            content(method.unwrap_or_else(|| panic!("no method {name}")))
        };
        let theirs = types.get("FB_Ptr").unwrap().method_infos();
        assert_eq!(theirs.len(), 32);
        for theirs in theirs {
            let ours = method(&["Lists", "Others"], theirs.name());
            assert_eq!(ours, content(theirs), "{}", theirs.name());
        }
        for name in [
            "AddInts",
            "Greet",
            "Shift",
            "Stats",
            "SumBytes",
            "ResetCalls",
            "Warm",
        ] {
            let theirs = method(&["FB_Calc", "FB_Child"], name);
            assert_eq!(method(&["Calc"], name), theirs, "{name}");
        }
        assert_eq!(types.get("Calc").unwrap().method_infos().len(), 7);
    }
    Ok(())
}

#[test]
fn the_functions_still_work() {
    let (mut calc, mut length) = (Calc { calls: 0 }, 0);
    assert_eq!(calc.add_ints(i16::MAX, 1), 32768);
    assert_eq!(calc.greet("you", &mut length), "Hello you");
    assert_eq!((calc.calls, length), (1, 3));
    assert_eq!(calc.sum_bytes(2, &[1, 2, 3]), 3);
}

/// TwinCAT ignores a wrong length. Here, the description fails.
#[test]
fn a_wrong_length_is_an_error() {
    #[track_caller]
    fn assert_error<T: AdsMethods>(message: &str) {
        let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        let result = types.add_with("FB_A", |f| f.function_block().methods::<T>().finish());
        let error = result.unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        assert!(types.is_empty());
    }
    macro_rules! methods {
        ($name:ident, |$f:ident| $body:expr) => {
            struct $name;
            impl AdsMethods for $name {
                fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
                    let $f = f.method("A");
                    $body;
                }
            }
        };
    }
    methods!(Typo, |f| f.input::<u32>("n").input_named_with(
        "p",
        "POINTER TO INT",
        |p| p.length_is("m")
    ));
    assert_error::<Typo>("method `A`: there is no parameter `m` before the list `p`");

    methods!(Late, |f| f
        .input_named_with("p", "POINTER TO INT", |p| p.length_is("n"))
        .input::<u32>("n"));
    assert_error::<Late>("there is no parameter `n` before the list `p`");

    methods!(NoInteger, |f| f.input::<f64>("n").input_named_with(
        "p",
        "POINTER TO INT",
        |p| p.length_is("n")
    ));
    assert_error::<NoInteger>("the length `n` is not an input with an integer type");

    methods!(Output, |f| f.output::<u32>("n").input_named_with(
        "p",
        "POINTER TO INT",
        |p| p.length_is("n")
    ));
    assert_error::<Output>("the length `n` is not an input with an integer type");

    methods!(NoPointer, |f| f
        .input::<u32>("n")
        .input_with::<i16>("p", |p| p.length_is("n")));
    assert_error::<NoPointer>("only a pointer can have a length, not `p`");

    methods!(OutValue, |f| f.input_with::<i16>("a", |p| p.rpc_out()));
    assert_error::<OutValue>("only an input that is a pointer can be returned, not `a`");

    methods!(Twice, |f| f.input::<i16>("a").output::<i16>("A"));
    assert_error::<Twice>("'A' is already used");
}

/// A method can belong to a type with generic parameters, and can have `Self` in its parameters.
#[test]
fn generic_types() -> Result {
    #[derive(AdsType)]
    #[ads_type(function_block, methods)]
    struct Buffer<T> {
        last: T,
    }

    #[ads_methods]
    impl<T> Buffer<T> {
        const SIZE: u32 = 4;

        fn push(&mut self, count: u32, #[ads_type(length_is = count)] values: &[T]) -> bool {
            count <= Self::SIZE
        }

        #[cfg(any())]
        fn missing(&self, a: NoSuchType) {}

        fn swap(&mut self, #[ads_type(as = ReferenceTo<Self>, unchecked)] other: u64) {}
    }

    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let methods = types.add::<Buffer<i16>>()?.method_infos();
    assert_eq!(methods.len(), 2);
    assert_eq!(methods[0].parameters()[1].type_name(), "POINTER TO INT");
    assert_eq!(
        methods[1].parameters()[0].type_name(),
        "REFERENCE TO Buffer"
    );
    Ok(())
}

#[derive(AdsType)]
#[ads_type(name = "FB_Base", function_block, methods)]
struct BaseBlock;

#[ads_methods]
impl BaseBlock {
    #[ads_type(name = "Reset")]
    fn reset(&self) {}
    #[ads_type(name = "Stop")]
    fn stop(&self) {}
}

#[derive(AdsType)]
#[ads_type(name = "FB_Kid", function_block, methods)]
struct KidBlock {
    #[ads_type(extends)]
    base: BaseBlock,
}

#[ads_methods]
impl KidBlock {
    #[ads_type(name = "Start")]
    fn start(&self) {}
    #[ads_type(name = "Stop")]
    fn stop(&self) -> bool {
        true
    }
}

/// As for `FB_TcMessage` of Beckhoff, which extends `FB_TcEventBase`.
#[test]
fn the_methods_of_the_base_come_first() -> Result {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let kid = types.add::<KidBlock>()?;
    let methods: Vec<_> = kid
        .method_infos()
        .iter()
        .map(|method| (method.name(), method.return_type().is_some()))
        .collect();
    assert_eq!(
        methods,
        [("Reset", false), ("Start", false), ("Stop", true)]
    );
    Ok(())
}
