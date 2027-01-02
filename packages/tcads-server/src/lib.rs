// The README has a Tokio example, so it only compiles with both features. `ReadmeDoctests` tests it.
#![cfg_attr(not(doctest), doc = include_str!("../README.md"))]

#[cfg(any(feature = "blocking", feature = "tokio"))]
pub mod devices;
pub mod error;
#[cfg(feature = "routing")]
pub mod routing;
#[cfg(any(feature = "blocking", feature = "tokio"))]
pub mod tasks;

pub use tcads_core as core;
pub use tcads_io as io;

pub use error::{Error, Result};

/// Compiles the README's examples as doctests, so they cannot drift from the API.
#[cfg(all(doctest, feature = "blocking", feature = "tokio"))]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
