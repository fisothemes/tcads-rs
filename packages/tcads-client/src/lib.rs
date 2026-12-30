#![doc = include_str!("../README.md")]

pub mod devices;
pub mod error;
pub mod notification;
pub mod tasks;

pub use error::{Error, Result};
pub use notification::AdsNotification;
pub use tcads_core as core;
pub use tcads_io as io;
pub use tcads_serde as serde;
