//! Answers ADS requests with async functions, one for each address.
//!
//! An [`AdsDeviceRouter`] maps index groups and offsets to handlers, and [`serve`] runs it on an
//! [`AdsDevice`](crate::devices::tokio::AdsDevice). It answers sum commands too: each of their parts
//! is handled like a request of its own.
//!
//! To handle requests yourself, use [`AdsDevice::recv`](crate::devices::tokio::AdsDevice::recv)
//! instead.
//!
//! # Example
//!
//! An oven with a temperature that clients can read, and a setpoint that they can also write.
//!
//! ```no_run
//! use std::sync::{Arc, Mutex};
//! use std::time::Duration;
//! use tcads_server::core::{AdsDeviceVersion, AdsReturnCode};
//! use tcads_server::devices::tokio::AdsDevice;
//! use tcads_server::routing::{AdsDeviceRouter, Data, State, read, serve};
//!
//! const OVEN: u32 = 0x1000;
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let app = AdsDeviceRouter::new()
//!         .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
//!         .route((OVEN, 0), read(temperature))
//!         .route((OVEN, 4), read(setpoint).write(set_setpoint))
//!         .with_state(Oven::default());
//!
//!     let device = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
//!     serve(device, app).await?;
//!     Ok(())
//! }
//!
//! #[derive(Clone, Default)]
//! struct Oven {
//!     setpoint: Arc<Mutex<f32>>,
//! }
//!
//! async fn temperature() -> Data<f32> {
//!     Data(21.5)
//! }
//!
//! async fn setpoint(State(oven): State<Oven>) -> Data<f32> {
//!     Data(*oven.setpoint.lock().unwrap())
//! }
//!
//! async fn set_setpoint(
//!     State(oven): State<Oven>,
//!     Data(new): Data<f32>,
//! ) -> Result<(), AdsReturnCode> {
//!     if new > 300.0 {
//!         return Err(AdsReturnCode::AdsErrDeviceInvalidData);
//!     }
//!     *oven.setpoint.lock().unwrap() = new;
//!     Ok(())
//! }
//! ```
//!
//! # Handlers
//!
//! A handler is an async function. Its arguments say what it needs from the request, and each of them
//! implements [`FromAdsRequest`]. What it returns depends on the operation:
//!
//! | Operation | Returns |
//! |---|---|
//! | [`read`], [`read_write`] | [`Data`] or [`RawData`] |
//! | [`write`](fn@write) | `()` |
//! | [`subscribe`](fn@subscribe) | [`Samples`], or a value with [`poll`] |
//! | [`read_state`](AdsDeviceRouter::read_state) | `AdsState`, or `(AdsState, DeviceState)` |
//! | [`write_control`](AdsDeviceRouter::write_control) | `()` |
//!
//! All of them can also return a `Result` with an [`AdsReturnCode`](tcads_core::AdsReturnCode).
//!
//! For a value that is only stored, pass a [`Variable`] to the route instead of handlers.
//!
//! # Order
//!
//! Requests of one client are handled one after the other, in the order in which they arrive. Requests
//! of different clients are handled at the same time, so handlers that share a value need a lock.
//! [`Route::concurrent`] turns the order off for a route.
//!
//! # Layers
//!
//! A layer runs around handlers, for example to log requests or to check who sent them. You can put one
//! on a handler, a route, a group of routes or the whole router. See [`AdsLayer`]. [`TimeoutLayer`] is
//! one of them.
//!
//! # Errors that the router sends
//!
//! | Situation | Error |
//! |---|---|
//! | No route in this index group | `AdsErrDeviceSrvNotSupp`, in a sum read `AdsErrDeviceInvalidGrp` |
//! | No route for this index offset | `AdsErrDeviceInvalidOffset` |
//! | The route does not have this operation | `AdsErrDeviceSrvNotSupp` |
//! | The client wrote too few or too many bytes | `AdsErrDeviceInvalidSize` |
//! | The client asked for fewer bytes than the value has | `AdsErrDeviceInvalidSize` |
//! | The bytes are not a valid value | `AdsErrDeviceInvalidData` |
//! | The client subscribes with another mode than cyclic or on change | `AdsErrDeviceInvalidParm` |
//! | The handler panicked | `AdsErrDeviceSrvNotSupp` |

mod address;
mod app;
mod error;
mod extract;
mod handler;
mod layer;
mod request;
mod respond;
mod route;
mod router;
mod serve;
mod subscribe;
mod table;
#[cfg(test)]
mod tests;
mod types;
mod variable;

pub use address::{Address, Offsets};
pub use error::SetupError;
pub use extract::{Client, Data, FromAdsRequest, RawData, State};
pub use handler::{Handler, Layered};
pub use layer::{AdsLayer, Next, Timeout, TimeoutLayer};
pub use request::{Operation, Request};
pub use respond::{IntoAdsData, IntoAdsState, IntoWriteResult, Response};
pub use route::{Route, read, read_write, subscribe, write};
pub use router::AdsDeviceRouter;
pub use serve::serve;
pub use subscribe::{Feed, IntoSamples, PollHandler, Samples, Subscribe, poll};
pub use variable::{Changes, Variable};
