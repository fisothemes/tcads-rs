//! Example 20: Subscribing to a Variable with Tokio
//! Run with: `cargo run --bin 20_rtime_subscribe_value`
//!
//! This example prints the next five values of `MAIN.nCount`, and stops after 30 seconds at the latest.
//!
//! A login with download ends the subscription, with the error `HandleInvalidated`.
//!
//! ## PREREQUISITE
//!
//! TwinCAT must run the project `twincat/TcAdsExamples.sln` on this computer, in Run mode.
//!
//! While the example runs, set `MAIN.bIncrement` to `TRUE` to see new values.

use std::time::Duration;
use tcads::client::AdsNotification;
use tcads::client::devices::tokio::AdsRuntime;
use tcads::client::{Error, Result};
use tcads::core::*;

#[tokio::main]
async fn main() -> Result<()> {
    println!("Connecting to the PLC runtime...");
    // 1. Connect to the local PLC runtime (Port 851)
    let device = AdsRuntime::connect(AmsAddr::from_local(851), Duration::from_secs(5)).await?;

    let sym_name = "MAIN.nCount";

    // 2. Subscribe to a variable's value changes
    let (mut rx, notif_handle) = device
        .subscribe_value::<u32>(
            sym_name,
            AdsTransMode::ServerOnChange,
            Duration::ZERO,
            Duration::ZERO,
        )
        .await?;

    println!("Subscribed to {}. Spawning background task...", sym_name);

    // 3. Move the receiver into a background Tokio task
    let task_handle = tokio::spawn(async move {
        for i in 1..=5 {
            match rx.recv().await {
                Ok(AdsNotification {
                    timestamp, value, ..
                }) => {
                    println!("[Background] Event {i}: {sym_name} = {value:?} at {timestamp}");
                }
                Err(Error::HandleInvalidated(sym)) => {
                    eprintln!(
                        "[Background] WARNING: Handle for '{sym}' was invalidated by symbol version change!"
                    );
                    break;
                }
                Err(e) => {
                    eprintln!("[Background] Subscription disconnected or failed: {e}");
                    break;
                }
            }
        }
    });

    // 4. Wait for 30 seconds or until the task is completed
    if tokio::time::timeout(Duration::from_secs(30), task_handle)
        .await
        .is_err()
    {
        println!("Timeout reached before 5 events! Unsubscribing...");
        device.unsubscribe_notification(notif_handle).await?;
    }

    Ok(())
}
