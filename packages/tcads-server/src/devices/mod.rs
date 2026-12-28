//! Server devices.
//!
//! The `blocking` and `tokio` modules will mirror each other. Only `blocking` is written so far.

pub mod ads_device;

/// Blocking server devices, built on [`std::net`] sockets and background threads.
#[cfg(feature = "blocking")]
pub mod blocking {
    pub use super::ads_device::blocking::{AdsDevice, Incoming, ShutdownToken};
    pub use crate::tasks::blocking::responder::Responder;
    pub use crate::tasks::blocking::{NotificationBatch, Notifier};
}

/// Tokio server devices. Not written yet.
#[cfg(feature = "tokio")]
pub mod tokio {}
