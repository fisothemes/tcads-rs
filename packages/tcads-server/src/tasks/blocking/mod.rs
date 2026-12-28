//! The blocking reader and writer threads, the [`AdsRequest`] enum, and the responders.
//!
//! [`AmsRequestReader`] parses frames from the router into [`AdsRequest`]s.
//! [`AmsResponseWriter`] sends responses back in the order they were given. Each request
//! carries a [`Responder`](responder::Responder) that answers it. The [`Registry`] connects them:
//! it knows which requests are unanswered and which subscriptions are open, and queues every
//! outgoing frame. A [`Notifier`] sends the samples of one subscription, and a
//! [`NotificationBatch`] those of many at once.

pub mod notification_batch;
pub mod notifier;
pub mod reader;
pub mod registry;
pub mod request;
pub mod responder;
pub mod sum;
pub mod writer;

pub use notification_batch::NotificationBatch;
pub use notifier::Notifier;
pub use reader::AmsRequestReader;
pub use registry::Registry;
pub use request::AdsRequest;
pub use writer::AmsResponseWriter;
