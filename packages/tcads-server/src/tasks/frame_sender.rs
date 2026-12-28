//! The queue to the writer, blocking or Tokio.

#[cfg(feature = "blocking")]
use std::sync::mpsc::Sender as BlockingSender;
use tcads_core::AmsFrame;
#[cfg(feature = "tokio")]
use tokio::sync::mpsc::UnboundedSender as TokioSender;

/// Queues frames for the writer thread of a blocking server or the writer task of a Tokio one.
///
/// This is the only thing the shared code needs to know about the kind of server it runs in.
/// Neither queue has a limit, so sending never waits, and works the same in async code.
#[derive(Debug, Clone)]
pub enum FrameSender {
    /// The queue to a writer thread.
    #[cfg(feature = "blocking")]
    Blocking(BlockingSender<AmsFrame>),
    /// The queue to a writer task.
    #[cfg(feature = "tokio")]
    Tokio(TokioSender<AmsFrame>),
}

impl FrameSender {
    /// Queues a frame.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the writer has stopped.
    pub fn send(&self, frame: AmsFrame) -> crate::Result<()> {
        match self {
            #[cfg(feature = "blocking")]
            Self::Blocking(tx) => tx.send(frame).map_err(|_| crate::Error::Disconnected),
            #[cfg(feature = "tokio")]
            Self::Tokio(tx) => tx.send(frame).map_err(|_| crate::Error::Disconnected),
        }
    }
}

#[cfg(feature = "blocking")]
impl From<BlockingSender<AmsFrame>> for FrameSender {
    fn from(tx: BlockingSender<AmsFrame>) -> Self {
        Self::Blocking(tx)
    }
}

#[cfg(feature = "tokio")]
impl From<TokioSender<AmsFrame>> for FrameSender {
    fn from(tx: TokioSender<AmsFrame>) -> Self {
        Self::Tokio(tx)
    }
}
