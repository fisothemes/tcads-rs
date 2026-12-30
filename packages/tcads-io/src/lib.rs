// The README has a Tokio example, so it only compiles with both features. `ReadmeDoctests` tests it.
#![cfg_attr(not(doctest), doc = include_str!("../README.md"))]

/// Synchronous (blocking) I/O utilizing [`std::net`] and [`std::io`].
#[cfg(feature = "blocking")]
pub mod blocking;

/// Asynchronous I/O utilizing [`tokio::net`](::tokio::net) and [`tokio::io`](::tokio::io).
#[cfg(feature = "tokio")]
pub mod tokio;

/// Runtime-agnostic asynchronous I/O utilizing [`futures::io`](::futures::io).
#[cfg(feature = "futures")]
pub mod futures;

#[cfg(any(feature = "tokio", feature = "futures"))]
mod partial_frame;

pub use tcads_core as core;

/// Compiles the README's examples as doctests, so they cannot drift from the API.
#[cfg(all(doctest, feature = "blocking", feature = "tokio"))]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
