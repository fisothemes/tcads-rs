//! The machinery underneath the server devices.
//!
//! Most servers only need [`AdsRequest`] and the [`Responder`](responder::Responder) it carries.
//! These, the [`Notifier`], the [`NotificationBatch`] and the [`Registry`] are the same types for
//! the blocking and the Tokio server, so code that answers requests works with both. Only the
//! reader and the writer differ. They are public for power users building their own server device
//! on top of them.
//!
//! - [`AdsRequest`] is a request from a client, with the [`Responder`](responder::Responder) that
//!   answers it.
//! - A [`Notifier`] sends the samples of one subscription, and a [`NotificationBatch`] those of
//!   many at once.
//! - The [`Registry`] connects them. It knows which requests are unanswered and which
//!   subscriptions are open, and queues everything that goes out on a [`FrameSender`].
//!
//! # Frames the reader handles
//!
//! Every ADS request with a readable header gets exactly one answer. Either it goes to the user
//! as an [`AdsRequest`], or the reader answers it itself:
//!
//! - `Ok` for a request to end a subscription. The user receives
//!   [`AdsRequest::NotificationClosed`]. A sum delete gets one result per handle.
//! - `AdsErrDeviceNotifyHndInvalid` for a request to end a subscription that does not exist or
//!   belongs to another client.
//! - `AdsErrDeviceBusy` for any other request while 10,000 requests wait, or while they take up
//!   256 MiB. A request waits until its answer is written. At twice these limits, requests are
//!   dropped without an answer.
//! - `AdsErrDeviceSrvNotSupp` for a command the server does not handle yet.
//! - `AdsErrDeviceInvalidSize` for a sum read whose answer would not fit in one frame.
//! - `AdsErrDeviceInvalidParm` for a request whose body does not parse, a request sent with
//!   the response flag set, or a request that already carries an error code.
//!
//! Some frames are dropped without an answer, because nobody is waiting for one:
//!
//! - Device notifications. One that comes back because its client could not be reached ends every
//!   subscription of that client, and the user receives [`AdsRequest::NotificationClosed`] for
//!   each.
//! - Responses that carry an error code. Answering these could bounce errors back and forth
//!   forever.
//! - Frames without a readable ADS header, because there is no address to answer.

mod dispatch;
pub mod frame_sender;
pub mod load;
pub mod notification_batch;
pub mod notifier;
pub mod outgoing;
pub mod registry;
pub mod request;
pub mod responder;
pub mod sum;
#[cfg(all(test, feature = "blocking"))]
mod test_util;

#[cfg(feature = "blocking")]
pub mod blocking;
#[cfg(feature = "tokio")]
pub mod tokio;

pub use frame_sender::FrameSender;
pub use notification_batch::NotificationBatch;
pub use notifier::Notifier;
pub use outgoing::Outgoing;
pub use registry::Registry;
pub use request::AdsRequest;
