//! Server devices.
//!
//! The `blocking` and `tokio` modules mirror each other. They share everything except the device
//! itself.

pub mod ads_device;

/// Blocking server devices, built on [`std::net`] sockets and background threads.
#[cfg(feature = "blocking")]
pub mod blocking {
    pub use super::ads_device::ShutdownToken;
    pub use super::ads_device::blocking::{AdsDevice, Incoming};
    pub use crate::tasks::responder::Responder;
    pub use crate::tasks::{NotificationBatch, Notifier};
}

/// Tokio server devices, built on Tokio sockets and background tasks.
#[cfg(feature = "tokio")]
pub mod tokio {
    pub use super::ads_device::ShutdownToken;
    pub use super::ads_device::tokio::AdsDevice;
    pub use crate::tasks::responder::Responder;
    pub use crate::tasks::{NotificationBatch, Notifier};
}
