//! Example 44: TwinCAT 3 Events
//! Run with: `cargo run --bin 44_event_logger`
//!
//! This example uses the publisher of the TwinCAT 3 event logger (Port 132) to print the last logged
//! events and subscribe to new ones. It lets the PLC raise an alarm, prints the active alarms, and has
//! the alarm cleared again. Then the PLC and the example send a message each.
//!
//! The events stay in the event log of the target.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.
//! Its event class `RecipeEvents` has the texts, and `P_EventsExample` creates the events.

use std::time::Duration;
use tcads::client::devices::blocking::{AdsEventLogger, AdsEventReceiver, AdsRuntime};
use tcads::client::{Error, Result};
use tcads::core::{AdsEvent, AdsEventArgument, AdsEventSeverity, Guid};

/// The event class `RecipeEvents`, as shown in TwinCAT XAE.
const RECIPE_EVENTS: &str = "7C636716-3444-4D23-8249-517FBDCCC6BB";
/// The ID of the event `RecipeDone`.
const RECIPE_DONE: u32 = 3;
const SOURCE_NAME: &str = "tcads-rs example";
const ENGLISH: u32 = 1033;

fn main() -> Result<()> {
    let logger = AdsEventLogger::connect_local(Duration::from_secs(5))?;
    let runtime = AdsRuntime::connect_local(851, Duration::from_secs(5))?;

    println!("Last logged events:");
    for event in logger.get_logged_events(5)? {
        print_event(&logger, &event)?;
    }

    let (rx, _) = logger.subscribe()?;

    // The PLC resets its commands by itself.
    println!("\nRaising an alarm:");
    runtime.write_value("P_EventsExample.bRaiseDoorOpen", true)?;
    print_new_events(&logger, &rx)?;

    // Only alarms that are raised or wait for a confirmation are active. The others are in the log.
    println!("\nActive alarms:");
    for alarm in logger.get_active_alarms()? {
        print_event(&logger, &alarm)?;
    }

    println!("\nClearing the alarm and sending messages:");
    runtime.write_value("P_EventsExample.bClearDoorOpen", true)?;
    runtime.write_value("P_EventsExample.bSendRecipeDone", true)?;

    // The event logger expects the order Windows stores GUIDs in, hence the swap.
    let class = RECIPE_EVENTS
        .parse::<Guid>()
        .expect("a valid GUID")
        .swap_fields();

    logger.send_message(
        &AdsEvent::new_message(class, RECIPE_DONE, AdsEventSeverity::Info)
            .with_source_name(SOURCE_NAME)
            .with_arguments([
                AdsEventArgument::String("Waffles".into()),
                AdsEventArgument::F64(2.5),
            ]),
    )?;

    print_new_events(&logger, &rx)
}

/// Prints new events until none arrives for a second.
fn print_new_events(logger: &AdsEventLogger, rx: &AdsEventReceiver) -> Result<()> {
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(change) => {
                print!("{:?}: ", change.value().kind());
                print_event(logger, change.value().event())?;
            }
            Err(Error::Timeout) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

fn print_event(logger: &AdsEventLogger, event: &AdsEvent) -> Result<()> {
    println!(
        "[{:?}] {}: {}",
        event.severity(),
        event.source_name().unwrap_or("unknown"),
        logger.get_event_text(event, ENGLISH)?
    );

    Ok(())
}
