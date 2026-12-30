//! Example 10: Reading and Writing the TwinCAT System Log
//! Run with: `cargo run --bin 10_logger_basic`
//!
//! This example uses the TwinCAT System Logger (Port 100). It writes a message to the log and prints the
//! entries that arrive, until it finds its own message or has printed three.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must be running on this computer, in either Config or Run mode.

use std::time::Duration;
use tcads::client::devices::blocking::AdsLogger;
use tcads::core::LogMessageType;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    println!("Connecting to the TwinCAT System Logger...");

    // 1. Connect directly to the logger
    // This handles the port handshake and targets Port 100 automatically.
    let logger = AdsLogger::connect_local(Duration::from_secs(5))?;

    // 2. Subscribe to the logger notification stream
    let (rx, handle) = logger.subscribe()?;
    println!("Subscribed to Logger Notifications!");

    // 3. Write a custom message to the TwinCAT Logger!
    // We can combine MessageTypes using standard bitwise OR (|)
    println!("Writing a test message to the logger...");
    logger.write_log(
        LogMessageType::WARNING | LogMessageType::LOG,
        "RustClient",
        "Hello from tcads-rs! This is a custom log message.",
    )?;

    println!("\nWaiting for logs to arrive...");
    println!("---------------------------------------------------");

    // 4. Listen for events using the blocking iterator
    // We will easily catch the message we just sent, plus any other system noise!
    for (i, result) in rx.iter().enumerate() {
        let entry = result?.into_value();

        println!(
            "{}\t{} | '{}' ({}): {}",
            entry.message_type(),
            entry.timestamp(),
            entry.sender(),
            entry.sender_port(),
            entry.message()
        );

        // Exit after we receive our message (or 3 total messages)
        if entry.message().contains("tcads-rs") || i == 2 {
            println!("Test message received. Unsubscribing...");
            logger.unsubscribe(handle)?;
        }
    }

    Ok(())
}
