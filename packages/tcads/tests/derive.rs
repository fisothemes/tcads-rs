//! The derive macro has to work for programs that have only `tcads` as a dependency.
#![cfg(feature = "derive")]
#![allow(dead_code)]

use tcads::core::{AdsDescribeError, AdsTypeSet, AdsTypeTarget};
use tcads::derive::AdsType;

#[derive(AdsType)]
#[repr(u8)]
enum State {
    Off = 0,
    On = 1,
}

#[derive(AdsType)]
#[ads_type(name = "ST_Motor", size(16, 24))]
struct Motor {
    state: State,
    #[ads_type(as = PointerTo<WORD>)]
    status: u64,
    #[ads_type(bounds = 1..=2, string = 2)]
    names: [String; 2],
}

#[test]
fn derive_with_only_tcads() -> Result<(), AdsDescribeError> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let motor = types.add::<Motor>()?;
    let fields: Vec<_> = motor
        .field_infos()
        .iter()
        .map(|field| field.type_name())
        .collect();
    let expected = ["State", "POINTER TO WORD", "ARRAY [1..2] OF STRING(2)"];
    assert_eq!(fields, expected);
    Ok(())
}
