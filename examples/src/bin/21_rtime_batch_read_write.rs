//! Example 21: Reading and Writing Several Variables
//! Run with: `cargo run --bin 21_rtime_batch_read_write`
//!
//! This example uses `write_multi_values` and `read_multi_values`, which need only one request for several
//! variables. It sets `MAIN.bIncrement`, and changes the ID and the first three steps of the recipe in
//! `MAIN.fbCurrentRecipe`.
//!
//! If one variable fails, the whole call returns its error.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.

use serde::{Deserialize, Serialize};
use std::time::Duration;
use tcads::client::Result;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::core::AmsAddr;

fn main() -> Result<()> {
    println!("Connecting to the PLC runtime...");
    // 1. Connect to the local PLC runtime (Port 851)
    let device = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5))?;

    // 2. Build the recipe steps to be written.
    let partial_steps: Vec<(String, RecipeStep)> = (0..3)
        .map(|i| {
            let path = format!("MAIN.fbCurrentRecipe.arSteps[{i}]");
            let step = RecipeStep {
                command: match i {
                    0 => StepCommand::Pump,
                    1 => StepCommand::Heat,
                    _ => StepCommand::Mix,
                },
                target: 40.0 + (i as f64 * 15.0),
                duration_ms: 5000 * (i + 1),
            };
            (path, step)
        })
        .collect();

    let steps_refs = partial_steps
        .iter()
        .map(|(path, step)| (path.as_str(), step));

    // 3. Write to symbols in a single batched write.
    println!("Writing batch...");
    device
        .write_multi_values()
        .push("MAIN.bIncrement", &true)
        .push("MAIN.fbCurrentRecipe.Id", "BATCH_ID_01")
        .push_all(steps_refs)
        .execute()?;

    // 4. Read the symbols in a single batched read.
    let mut read_batch = device.read_multi_values([
        "MAIN.nCount",
        "MAIN.fbCurrentRecipe.Id",
        "MAIN.fbCurrentRecipe.arSteps[0]",
        "MAIN.fbCurrentRecipe.arSteps[1]",
    ])?;

    let count: u32 = read_batch.pop_front().unwrap()?;
    let recipe_id: String = read_batch.pop_front().unwrap()?;
    let steps: Vec<RecipeStep> = read_batch.into_iter_as().collect::<Result<_>>()?;

    println!("Count: {}", count);
    println!("Recipe ID: {:?}", recipe_id);
    for step in steps {
        println!("Step: {:?}", step);
    }

    Ok(())
}

/// Maps to an IEC 61131-3 ENUM (e.g. E_RecipeStepCommand)
#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Default)]
enum StepCommand {
    #[default]
    Idle,
    Heat,
    Cool,
    Mix,
    Pump,
}

/// Maps to a TwinCAT STRUCT (e.g. ST_RecipeStep)
#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Default)]
struct RecipeStep {
    command: StepCommand,
    target: f64,
    duration_ms: u32,
}
