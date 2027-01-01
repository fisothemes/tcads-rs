//! Example 47: PLC Types from Rust Types
//! Run with: `cargo run --bin 47_derive_types`
//!
//! This example describes a PLC struct with a Rust struct. It then converts a value to the bytes that a PLC
//! would have in its memory, and back. Use this to test your program without a PLC.
//!
//! This example doesn't need TwinCAT.

use std::error::Error;
use tcads::core::{AdsTypeSet, AdsTypeTarget};
use tcads::derive::AdsType;
use tcads::serde::{AdsTypeCache, Deserialize, Serialize, TypeProvider};

fn main() -> Result<(), Box<dyn Error>> {
    let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
    let motor = types.add::<Motor>()?;

    println!("{} has {} bytes:", motor.name(), motor.size());
    for field in motor.field_infos() {
        println!(
            "  {:3}  {}: {}",
            field.offset(),
            field.name(),
            field.type_name()
        );
    }

    let mut cache = AdsTypeCache::new(types.target().pointer_size());
    cache.insert_all(types);
    let info = cache.get_type_info("ST_Motor").ok_or("no ST_Motor")?;

    let motor = Motor {
        state: MotorState::Running,
        speed: 120.5,
        status: 0x8001,
        name: "Conveyor".into(),
        limits: [10, 20, 30],
    };
    let bytes = tcads::serde::to_vec(&motor, info, &cache)?;
    println!("\nIn the memory of a PLC: {bytes:02x?}");

    let read: Motor = tcads::serde::from_bytes(&bytes, info, &cache)?;
    println!("\nRead back: {read:?}");
    assert_eq!(read, motor);

    Ok(())
}

/// What the motor is doing
#[derive(AdsType, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[ads_type(name = "E_MotorState")]
#[repr(i16)]
enum MotorState {
    Stopped = 0,
    Running = 1,
    /// Needs a reset
    Error = 100,
}

/// A motor of the conveyor
#[derive(AdsType, Serialize, Deserialize, Debug, PartialEq)]
#[ads_type(name = "ST_Motor")]
struct Motor {
    #[ads_type(name = "eState")]
    state: MotorState,
    /// In mm/s
    #[ads_type(name = "fSpeed")]
    speed: f64,
    // By default, a `u16` is a UINT
    #[ads_type(name = "nStatus", as = WORD)]
    status: u16,
    // A STRING needs a length
    #[ads_type(name = "sName", string = 20)]
    name: String,
    // By default, an array starts at 0
    #[ads_type(name = "arLimits", bounds = 1..=3)]
    limits: [i32; 3],
}
