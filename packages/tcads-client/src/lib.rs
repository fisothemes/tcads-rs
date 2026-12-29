//! # TwinCAT ADS Client
//!
//! The high-level client layer for the **TwinCAT AMS/ADS** protocol.
//!
//! This crate takes the typed frames from `tcads-core`, pushes them over a `tcads-io` stream, and
//! gives you back device clients you can call from anywhere in your program: read a PLC variable
//! by name, subscribe to value changes, call a function block method, tail the TwinCAT log, query
//! licenses, or drive the system service on the target IPC.
//!
//! ## Getting Around
//!
//! - **[`devices`]** - the device clients, split into a `blocking` and a `tokio` module that
//!   mirror each other:
//!   - `AdsDevice` owns the connection and exposes the raw ADS command set: read, write,
//!     read/write, read state, write control, device info, notifications, and the Sum (batch)
//!     variants of each.
//!   - `AdsRuntime` talks to a PLC runtime (ports 851, 801–899, 301–399). Symbols by name, values
//!     through `serde`, subscriptions, batch reads and writes, and RPC.
//!   - `AdsLogger` reads and writes the TwinCAT system log on port 100.
//!   - `AdsEventLogger` reads and sends TwinCAT 3 events, messages and alarms, on port 132.
//!   - `AdsLicense` talks to the license server on port 30 (system ID, online license list, …).
//!   - `AdsSystemService` drives the host machine on port 10000: TwinCAT mode, file I/O, host
//!     processes, routes, the Windows registry, and the system clock.
//!   - `AdsRouter` reads the AMS router's memory use, registered ports, and connections on port 1.
//!   - `AdsRealtime` reads CPU settings, load and latency of the real-time core on port 200.
//!   - `AdsTask` reads the CPU time and cycle time of a real-time task on its own port, such as 350.
//!   - `AdsIo` lists the devices of the I/O configuration on port 300, and `AdsEtherCatMaster` reads
//!     and changes EtherCAT states on port 65535. Both were only tested in simulation.
//!   - `AdsCoe` reads and writes the parameters of an EtherCAT device through CoE. It was not
//!     tested with an EtherCAT slave.
//!   - `AdsAmsLogger` starts and stops captures of ADS traffic on port 10502.
//!   - `AdsDeviceExt` is the trait every high-level device implements: `device` / `target`, plus
//!     default methods such as `read_state`, `read_device_info`, `subscribe_state`,
//!     `write_control`, `subscribe_router`, and target-free `read` / `write` / `read_write` /
//!     notification helpers.
//! - **[`notification`]** - [`AdsNotification`], the channels that carry them, and guards that
//!   delete a subscription when dropped.
//! - **[`tasks`]** - the reader, the writer, and the three dispatchers underneath `AdsDevice`.
//!   Public so you can build your own device client on an existing connection.
//! - **[`error`]** - [`Error`] and [`Result`], returned by every fallible call in the crate.
//!
//! ## Feature Flags
//!
//! | Flag       | Default | What it enables                                                   |
//! |------------|---------|-------------------------------------------------------------------|
//! | `blocking` | Yes     | [`std::net`] sockets and background threads (`devices::blocking`) |
//! | `tokio`    | No      | Tokio sockets and background tasks (`devices::tokio`)             |
//!
//! Both can be enabled at the same time. Moving a blocking program to async is mostly a matter of
//! adding `.await`.
//!
//! ## Connecting
//!
//! Every high-level device offers three ways in through the local or remote AMS router:
//!
//! - **`connect` / `connect_local`** – through the local AMS router. Installing TwinCAT installs
//!   that router; every ADS message passes through it. On **Windows** it listens on TCP
//!   `127.0.0.1:48898`. On **Beckhoff RT Linux** and **TwinCAT/BSD** it is a Unix domain socket at
//!   `/run/ams/tcsyssrv.ams.sock` (see [UDS][uds]); `AdsDevice::connect` tries that path first on
//!   Unix and falls back to TCP. `connect_local` additionally asks the router for the local Net ID,
//!   which is what you want when the TwinCAT target system is set to `<Local>`.
//! - **`connect_remote`** – skips the local router and connects straight to the router on the
//!   target. Use it on machines that cannot run TwinCAT: a typical Linux or macOS development host,
//!   a container, or a bare Windows box. Your source Net ID has to be registered on the target as a
//!   static route first. See [Connecting without a local AMS router][routes].
//!
//! [routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
//! [uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
//!
//! ## Getting Started
//!
//! ### Reading and writing PLC symbols
//!
//! ```rust,no_run
//! use tcads_client::devices::blocking::AdsRuntime;
//! use tcads_core::AmsAddr;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // Connect to the first PLC runtime through the local AMS router
//!     let runtime = AdsRuntime::connect(AmsAddr::from_local(851), None)?;
//!
//!     // Symbols are resolved by instance path and cached after the first access
//!     let count: u32 = runtime.read_value("MAIN.nCount")?;
//!     runtime.write_value("MAIN.bIncrement", true)?;
//!
//!     // Several symbols in one round trip
//!     let mut batch = runtime.read_multi_values(["MAIN.nCount", "MAIN.fbCurrentRecipe.Id"])?;
//!     let count: u32 = batch.pop_front().unwrap()?;
//!     let recipe_id: String = batch.pop_front().unwrap()?;
//!
//!     // Call a method on a function block. Inputs and outputs follow a 0, 1, N rule:
//!     // `()` for none, the bare type for one, a tuple for several.
//!     let (quotient, remainder): (i32, i32) =
//!         runtime.rpc("MAIN.fbMath", "DivideValues", (100i32, 3i32))?;
//!
//!     Ok(())
//! }
//! ```
//!
//! ### Subscribing to value changes
//!
//! ```rust,no_run
//! use std::time::Duration;
//! use tcads_client::Error;
//! use tcads_client::devices::blocking::AdsRuntime;
//! use tcads_core::{AdsTransMode, AmsAddr};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let runtime = AdsRuntime::connect(AmsAddr::from_local(851), None)?;
//!
//!     let (rx, handle) = runtime.subscribe_value::<u32>(
//!         "MAIN.nCount",
//!         AdsTransMode::ServerOnChange,
//!         Duration::ZERO,
//!         Duration::ZERO,
//!     )?;
//!
//!     for result in rx.iter().take(5) {
//!         match result {
//!             Ok(n) => println!("MAIN.nCount = {} at {}", n.value(), n.timestamp()),
//!             // The PLC invalidated the handle behind the subscription
//!             Err(Error::HandleInvalidated(path)) => break,
//!             Err(err) => return Err(err.into()),
//!         }
//!     }
//!
//!     rx.unsubscribe()?;
//!
//!     Ok(())
//! }
//! ```
//!
//! ### Sharing one connection
//!
//! Connect once, then wrap the same `AdsDevice` in as many subsystem clients as you need. They
//! share the socket, the reader, and the writer.
//!
//! ```rust,no_run
//! use std::time::Duration;
//! use tcads_client::devices::blocking::{
//!     AdsDevice, AdsLicense, AdsLogger, AdsRuntime, AdsSystemService,
//! };
//! use tcads_core::{AmsAddr, AmsNetId, LogMessageType};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let device = AdsDevice::connect(Duration::from_secs(5))?;
//!
//!     let runtime = AdsRuntime::new(device.clone(), AmsAddr::from_local(851));
//!     let logger = AdsLogger::new(device.clone(), AmsNetId::local());
//!     let system = AdsSystemService::new(device.clone(), AmsNetId::local());
//!     let license = AdsLicense::new(device.clone(), AmsNetId::local());
//!
//!     logger.write_log(LogMessageType::WARNING, "RustClient", "Starting up...")?;
//!     println!("TwinCAT version: {}", system.get_product_version()?);
//!     println!("System ID: {}", license.get_system_id()?);
//!
//!     // Dropping the last clone tears the connection down, or do it explicitly
//!     device.shutdown()?;
//!
//!     Ok(())
//! }
//! ```
//!
//! ### Async
//!
//! ```rust,no_run
//! use tcads_client::devices::tokio::AdsRuntime;
//! use tcads_core::AmsAddr;
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let runtime = AdsRuntime::connect(AmsAddr::from_local(851), None).await?;
//!
//!     let count: u32 = runtime.read_value("MAIN.nCount").await?;
//!     runtime.write_value("MAIN.bIncrement", true).await?;
//!
//!     Ok(())
//! }
//! ```
//!
//! Async receivers take `&mut self` in `recv` and have no `recv_timeout` or `iter`. Wrap `recv` in
//! `tokio::time::timeout` and drive it from a loop instead.
//!
//! ## The Connection Model
//!
//! Connecting splits the socket into a reader half and a writer half, then spawns one background
//! worker for each: threads under `blocking`, tasks under `tokio`.
//!
//! The writer takes frames from a channel and writes them in FIFO order, so callers never hold a
//! lock on the socket. The reader parses each incoming frame and hands it to one of three
//! dispatchers in [`tasks`], keyed by AMS command: `AmsRequestDispatcher` for command responses
//! and the `PortConnect` and `GetLocalNetId` handshakes, `AdsNotificationDispatcher` for device
//! notification samples, and `RouterNotificationDispatcher` for router state changes. Invoke IDs
//! match responses to their callers, so any number of threads or tasks can have requests in flight
//! at once.
//!
//! A notification subscription registers before its request goes out, keyed by invoke ID, then
//! moves to the notification handle when the response arrives, before the reader looks at the next
//! frame. A sample sent right after the response is not lost.
//!
//! Dropping the last `AdsDevice` clone, or calling `shutdown`, sends a `PortClose` to the router,
//! which closes the connection. That ends the writer and the reader. Pending callers get
//! [`Error::Disconnected`] and notification receivers get [`Err`] on their next `recv`.
//!
//! ## The Symbol Cache
//!
//! `AdsRuntime` resolves a symbol path once and caches its type metadata, its size, whether writes
//! need a read-modify-write cycle, and its handle. Type descriptions are shared, so a thousand
//! instances of one function block hold one type description between them. `preload` fetches the
//! whole type dictionary and symbol table in two bulk transfers, if you would rather pay that cost
//! up front than have each first access pay its own.
//!
//! A login with download invalidates every handle. An online change that deletes a variable
//! invalidates the handle of that one. A `read_value` or
//! `write_value` on a stale handle returns [`Error::HandleInvalidated`] and flushes the cache; call
//! again and the symbol resolves fresh. A subscription has no failing call of its own, so the PLC
//! pushes a zero-length sample instead, which surfaces as the same error. Subscriptions are not
//! renewed automatically, because the type or the size may have changed. Decide that it is safe,
//! then subscribe again.
//!
//! Invalid handles need no release call, because the PLC has already discarded them.
//!
//! An online change does not change the symbol version, and handles and subscriptions can survive
//! it. So if it changes the type of a variable, you may get no error at all, and a wrong value,
//! because the client still uses the type it cached. After an online change that touches the types
//! you use, call `invalidate_symbol_cache` and subscribe again.

pub mod devices;
pub mod error;
pub mod notification;
pub mod tasks;

pub use error::{Error, Result};
pub use notification::AdsNotification;
pub use tcads_core as core;
pub use tcads_io as io;
pub use tcads_serde as serde;
