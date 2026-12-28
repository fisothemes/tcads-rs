//! Example 31: A PLC Connection That Reconnects.
//! Run with: `cargo run --bin 31_app_reconnect`
//!
//! This example demonstrates a small struct, `Plc`, for programs where the PLC is one of several
//! instruments. It keeps the connection working, so the rest of the program can carry on.
//!
//! A task reads the PLC every second. It connects again when:
//!
//! - an online change or a login with download changed the PLC program.
//! - TwinCAT restarted.
//! - the connection was lost.
//!
//! ## PREREQUISITE
//!
//! Open `twincat/TcAdsExamples.sln` in TwinCAT XAE, activate the configuration
//! on your local machine, and put the PLC into RUN mode.
//!
//! While this runs, try an online change, a login with download, or a restart of TwinCAT.

use std::sync::{Arc, RwLock};
use std::time::Duration;
use tcads::client::Error;
use tcads::client::devices::tokio::AdsRuntime;
use tcads::core::{AdsTransMode::ServerOnChange, AmsAddr};
use tokio::time::sleep;

const TIMEOUT: Duration = Duration::from_secs(2);
const CYCLE: Duration = Duration::from_millis(100);
const SECOND: Duration = Duration::from_secs(1);

/// Goes up with every online change. Every TwinCAT 3 PLC program has it.
const ONLINE_CHANGES: &str = "TwinCAT_SystemInfoVarList._AppInfo.OnlineChangeCnt";

#[tokio::main]
async fn main() -> Result<(), Error> {
    let plc = Plc::connect(AmsAddr::from_local(851)).await?;

    tokio::spawn(show_count(plc.clone()));

    // Another instrument, such as a scale. It carries on while the PLC is gone.
    loop {
        println!("Scale: 12.5 g");

        // Count it in the PLC.
        if let Err(e) = plc.runtime().write_value("MAIN.bIncrement", &true).await {
            println!("Not counted: {e}");
        }
        sleep(SECOND).await;
    }
}

/// Prints every new count. Subscribes again when the subscription ends.
async fn show_count(plc: Plc) {
    loop {
        let subscription = plc
            .runtime()
            .subscribe_value::<u32>("MAIN.nCount", ServerOnChange, Duration::ZERO, CYCLE)
            .await;

        if let Ok((mut counts, _)) = subscription {
            while let Ok(count) = counts.recv().await {
                println!("Count: {}", count.value());
            }
        }
        sleep(SECOND).await;
    }
}

/// A PLC that connects again by itself.
#[derive(Clone)]
struct Plc {
    runtime: Arc<RwLock<AdsRuntime>>,
}

/// The symbol version and the number of online changes. A new program changes at least one.
type Program = (u8, u32);

impl Plc {
    /// Connects, and starts a task that looks after the connection until your program ends.
    async fn connect(addr: AmsAddr) -> Result<Self, Error> {
        let (runtime, program) = open(addr).await?;
        let plc = Self {
            runtime: Arc::new(RwLock::new(runtime)),
        };
        tokio::spawn(plc.clone().look_after(addr, program));

        Ok(plc)
    }

    /// The current connection. Its methods return an error while the PLC is gone.
    ///
    /// Call this each time you need it. A connection you keep stops working after a reconnect.
    fn runtime(&self) -> AdsRuntime {
        self.runtime.read().unwrap().clone()
    }

    /// Connects again when the PLC is gone or has a new program.
    async fn look_after(self, addr: AmsAddr, mut program: Program) {
        loop {
            sleep(SECOND).await;
            let runtime = self.runtime();

            match read_program(&runtime).await {
                Ok(now) if now == program => continue,
                Ok(_) => println!("The PLC program changed."),
                Err(e) => println!("Lost the PLC: {e}"),
            }

            // The old connection may use old types. This also ends its subscriptions.
            runtime.shutdown().await;

            if let Ok((runtime, now)) = open(addr).await {
                *self.runtime.write().unwrap() = runtime;
                program = now;
                println!("Connected again.");
            }
        }
    }
}

async fn open(addr: AmsAddr) -> Result<(AdsRuntime, Program), Error> {
    let runtime = AdsRuntime::connect(addr, TIMEOUT).await?;
    let program = read_program(&runtime).await?;

    Ok((runtime, program))
}

async fn read_program(runtime: &AdsRuntime) -> Result<Program, Error> {
    let version = runtime.get_symbol_version().await?;
    let online_changes = runtime.read_value(ONLINE_CHANGES).await?;

    Ok((version, online_changes))
}
