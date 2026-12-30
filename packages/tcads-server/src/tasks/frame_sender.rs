//! The queue to the writer, blocking or Tokio.

use super::Outgoing;
#[cfg(feature = "blocking")]
use std::sync::mpsc::Sender as BlockingSender;
#[cfg(feature = "tokio")]
use tokio::sync::mpsc::UnboundedSender as TokioSender;

/// Queues frames for the writer thread of a blocking server or the writer task of a Tokio one.
///
/// This is the only thing the shared code needs to know about the kind of server it runs in.
/// Neither queue has a limit, so sending never waits, and works the same in async code. Samples do
/// not fill it: a subscription has one entry at most, and its samples wait in a queue of their own.
#[derive(Debug, Clone)]
pub enum FrameSender {
    /// The queue to a writer thread.
    #[cfg(feature = "blocking")]
    Blocking(BlockingSender<Outgoing>),
    /// The queue to a writer task.
    #[cfg(feature = "tokio")]
    Tokio(TokioSender<Outgoing>),
}

impl FrameSender {
    /// Queues a frame, or tells the writer that a subscription has samples.
    ///
    /// # Errors
    ///
    /// [`Error::Disconnected`](crate::Error::Disconnected) if the writer has stopped.
    pub fn send(&self, outgoing: impl Into<Outgoing>) -> crate::Result<()> {
        let outgoing = outgoing.into();
        match self {
            #[cfg(feature = "blocking")]
            Self::Blocking(tx) => tx.send(outgoing).map_err(|_| crate::Error::Disconnected),
            #[cfg(feature = "tokio")]
            Self::Tokio(tx) => tx.send(outgoing).map_err(|_| crate::Error::Disconnected),
        }
    }
}

#[cfg(feature = "blocking")]
impl From<BlockingSender<Outgoing>> for FrameSender {
    fn from(tx: BlockingSender<Outgoing>) -> Self {
        Self::Blocking(tx)
    }
}

#[cfg(feature = "tokio")]
impl From<TokioSender<Outgoing>> for FrameSender {
    fn from(tx: TokioSender<Outgoing>) -> Self {
        Self::Tokio(tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcads_core::{AmsCommand, AmsFrame};

    fn frame() -> AmsFrame {
        AmsFrame::empty(AmsCommand::PortClose)
    }

    #[cfg(feature = "blocking")]
    #[test]
    fn sending_fails_once_the_writer_thread_is_gone() {
        let (tx, rx) = std::sync::mpsc::channel();
        let sender = FrameSender::from(tx);
        sender.send(frame()).unwrap();
        assert!(matches!(rx.recv(), Ok(Outgoing::Frame(f)) if f == frame()));
        drop(rx);
        assert!(matches!(
            sender.send(frame()),
            Err(crate::Error::Disconnected)
        ));
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn sending_fails_once_the_writer_task_is_gone() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = FrameSender::from(tx);
        sender.send(frame()).unwrap();
        assert!(matches!(rx.recv().await, Some(Outgoing::Frame(f)) if f == frame()));
        drop(rx);
        assert!(matches!(
            sender.send(frame()),
            Err(crate::Error::Disconnected)
        ));
    }
}
