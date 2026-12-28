//! # TwinCAT ADS Server
//!
//! A framework for building custom ADS servers and devices in Rust.
//!
//! An ADS server registers a port on an AMS router and answers the ADS requests that clients
//! send to that port. Any ADS client can then talk to it like any other TwinCAT device: read
//! its device info and state, read and write its index groups, or change its state.
//!
//! > **Work in progress.** The blocking server handles every plain ADS command, sum commands and
//! > notifications. The Tokio server is not written yet, and the API may still change.
//!
//! ## Getting Around
//!
//! - **[`devices`]** - the server devices. [`AdsDevice`](devices::blocking::AdsDevice) registers
//!   a port on an AMS router and hands you each request it receives, together with the
//!   [`Responder`](tasks::blocking::responder::Responder) that answers it.
//! - **[`tasks`]** - the reader and writer threads underneath `AdsDevice`, the
//!   [`AdsRequest`](tasks::blocking::AdsRequest) enum, and the responders.
//! - **[`error`]** - [`Error`] and [`Result`], returned by every fallible call in the crate.
//!
//! ## Feature Flags
//!
//! | Flag       | Default | What it enables                                                   |
//! |------------|---------|-------------------------------------------------------------------|
//! | `blocking` | Yes     | [`std::net`] sockets and background threads (`devices::blocking`) |
//! | `tokio`    | No      | Tokio sockets and background tasks (not written yet)              |
//!
//! ## Connecting
//!
//! A server needs an AMS router to register its port on:
//!
//! - **`bind`** – through the local AMS router. On **Windows** it listens on TCP
//!   `127.0.0.1:48898`. On **Beckhoff RT Linux** and **TwinCAT/BSD** it is a Unix domain socket
//!   at `/run/ams/tcsyssrv.ams.sock` (see [UDS][uds]); `bind` tries that path first on Unix and
//!   falls back to TCP. `bind_tcp` and `bind_uds` require one transport.
//! - **`bind_remote`** – skips the local router and connects straight to the router on another
//!   machine. Your source Net ID has to be registered there as a static route first. See
//!   [Connecting without a local AMS router][routes].
//!
//! [routes]: https://github.com/fisothemes/tcads-rs/blob/master/docs/static-routes.md
//! [uds]: https://github.com/fisothemes/tcads-rs/blob/master/docs/unix-domain-sockets.md
//!
//! ## Getting Started
//!
//! A server on port 26777 that answers device info and state requests. Every request it does
//! not handle is answered with `AdsErrDeviceAborted` when its responder is dropped.
//!
//! ```rust,no_run
//! use std::time::Duration;
//! use tcads_core::{AdsDeviceVersion, AdsState};
//! use tcads_server::devices::blocking::AdsDevice;
//! use tcads_server::tasks::blocking::AdsRequest;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let server = AdsDevice::bind(26777, Duration::from_secs(5))?;
//!
//!     for request in server.incoming() {
//!         match request {
//!             AdsRequest::ReadDeviceInfo(resp) => {
//!                 resp.ok(AdsDeviceVersion::new(0, 2, 2), "Rust Server")?
//!             }
//!             AdsRequest::ReadState(resp) => resp.ok(AdsState::Run, 0)?,
//!             _ => {}
//!         }
//!     }
//!
//!     server.join()?;
//!     Ok(())
//! }
//! ```
//!
//! Any ADS client can now reach it, for example with `tcads-client`:
//!
//! ```rust,ignore
//! let client = tcads_client::devices::blocking::AdsDevice::connect(Duration::from_secs(5))?;
//! let (version, name) = client.read_device_info(AmsAddr::from_local(26777))?;
//! ```

pub mod devices;
pub mod error;
pub mod tasks;

pub use tcads_core as core;
pub use tcads_io as io;

pub use error::{Error, Result};
