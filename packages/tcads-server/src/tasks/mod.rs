//! The machinery underneath the server devices.
//!
//! Most servers only need [`AdsRequest`](blocking::AdsRequest) and the
//! [`Responder`](blocking::responder::Responder) it carries. The reader and writer are public
//! for power users building their own server device on top of them.

#[cfg(feature = "blocking")]
pub mod blocking;
#[cfg(feature = "tokio")]
pub mod tokio;
