//! Example 47: PLC Types from Rust Types
//! Run with: `cargo run --bin 47_derive_types`
//!
//! This example describes a PLC struct with a Rust struct. It then turns a value into the bytes that a PLC
//! would have in its memory, and back. You can use this to test your program without a PLC.
//!
//! It needs no TwinCAT.

use std::error::Error;
use tcads::core::{AdsTypeSet, AdsTypeTarget};
use tcads::derive::AdsType;
use tcads::serde::{AdsTypeCache, Deserialize, Serialize, TypeProvider};

// Serde and ADS have their own names. Here they are the same: the names of the Rust fields.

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
    state: MotorState,
    /// In mm/s
    speed: f64,
    // A `u16` is a UINT, so a WORD has to be named
    #[ads_type(as = WORD)]
    status: u16,
    // A PLC needs to know how long a text can be
    #[ads_type(string = 20)]
    name: String,
    // An array of Rust starts at 0, one of a PLC where you want
    #[ads_type(bounds = 1..=3)]
    limits: [i32; 3],
}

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
