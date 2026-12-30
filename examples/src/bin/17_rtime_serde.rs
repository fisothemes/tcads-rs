//! Example 17: Converting a Recipe Yourself
//! Run with: `cargo run --bin 17_rtime_serde`
//!
//! This example gets the PLC's types, converts a Rust struct to bytes with `tcads-serde`, and writes them to
//! `MAIN.fbCurrentRecipe`. Then it reads the recipe back. It replaces the current recipe.
//!
//! `write_value` does all of this in one call, see example 19.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.

use std::time::Duration;
use tcads::client::devices::blocking::AdsRuntime;
use tcads::core::AmsAddr;
use tcads::serde::{AdsTypeCache, Deserialize, Serialize, TypeProvider};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    println!("Connecting to the PLC runtime...");
    // 1. Connect to the local PLC runtime (Port 851)
    let device = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5))?;

    // 2. Fetch the PLC metadata.
    // For this example, we use a "brute-force" approach by downloading the entire
    // PLC type system into our local cache. In a production scenario, you would
    // lazily fetch only the types you need.
    println!("Fetching PLC metadata (this may take a moment)...");
    let ptr_size = device.get_upload_info()?.platform_ptr_size().unwrap_or(8);
    let mut provider = AdsTypeCache::new(ptr_size);
    provider.insert_all(device.get_all_type_infos()?.filter_map(|res| res.ok()));

    // 3. Get the symbol location and structural type info for the Recipe.
    let symbol_name = "MAIN.fbCurrentRecipe";
    let sym_info = device.get_symbol_info(symbol_name)?;
    let type_info = provider.get_type_info(sym_info.type_name()).unwrap();

    // 4. Create and mutate the recipe steps in Rust.
    let mut recipe = Recipe {
        id: "New Recipe".into(),
        ..Default::default()
    };

    recipe.id = "New Recipe".into();

    recipe.steps[0] = RecipeStep {
        command: StepCommand::Heat,
        target: 80.0,
        duration_ms: 100_000,
    };
    recipe.steps[1] = RecipeStep {
        command: StepCommand::Mix,
        target: 25.0,
        duration_ms: 10_000,
    };
    recipe.steps[2] = RecipeStep {
        command: StepCommand::Pump,
        target: 100.0,
        duration_ms: 100_000,
    };
    recipe.steps[3] = RecipeStep {
        command: StepCommand::Cool,
        target: 40.0,
        duration_ms: 10_000,
    };
    recipe.steps[4] = RecipeStep {
        command: StepCommand::Idle,
        target: 0.0,
        duration_ms: 100_000,
    };

    // 5. Serialize the Rust struct into PLC bytes.
    // `FB_Recipe` is a function block, so it also stores pointers that the PLC needs. Reading the
    // current bytes first and serializing into them keeps those pointers. `to_vec` would replace
    // them with zeros.
    println!("Serializing Recipe to PLC byte layout...");
    let mut write_buf = device.read_bytes_by_info(&sym_info)?;
    tcads::serde::to_bytes(&recipe, &mut write_buf, type_info, &provider)?;

    // 6. Write the payload to the PLC.
    println!("Writing Recipe to '{}'...", symbol_name);
    device.write_bytes_by_info(&sym_info, write_buf)?;

    // 7. Read the raw bytes back from the PLC to prove it worked
    println!("Reading raw memory back from PLC...");
    let read_buf = device.read_bytes_by_info(&sym_info)?;

    // 8. Deserialize the raw bytes back into a new Rust struct
    println!("Deserializing raw bytes into Rust struct...");
    let updated_recipe: Recipe = tcads::serde::from_bytes(&read_buf, type_info, &provider)?;

    println!("\n--- Success! Downloaded Recipe ---");
    println!("{:#?}", updated_recipe);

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
    target: f64, // Matches LREAL
    duration_ms: u32,
}

/// Maps to a TwinCAT Function Block or STRUCT (e.g. FB_Recipe)
#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Default)]
struct Recipe {
    id: String,
    steps: [RecipeStep; 5],
}
