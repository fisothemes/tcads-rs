//! The blocking reader and writer threads.
//!
//! [`AmsRequestReader`] turns frames from the router into [`AdsRequest`]s. [`AmsResponseWriter`]
//! sends frames back in the order they were queued. Everything else is shared with the Tokio
//! server and lives in [`tasks`](super). It is re-exported here.

pub mod reader;
pub mod writer;

pub use super::{AdsRequest, NotificationBatch, Notifier, Registry};
pub use super::{notification_batch, notifier, registry, request, responder, sum};
pub use reader::AmsRequestReader;
pub use writer::AmsResponseWriter;
