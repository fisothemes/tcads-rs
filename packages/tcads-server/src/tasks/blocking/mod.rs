//! The blocking reader and writer threads, the [`AdsRequest`] enum, and the responders.
//!
//! [`AmsRequestReader`] parses frames from the router into [`AdsRequest`]s.
//! [`AmsResponseWriter`] sends responses back in the order they were given. Each request
//! carries a [`Responder`](responder::Responder) that answers it.

pub mod reader;
pub mod request;
pub mod responder;
pub mod writer;

pub use reader::AmsRequestReader;
pub use request::AdsRequest;
pub use writer::AmsResponseWriter;
