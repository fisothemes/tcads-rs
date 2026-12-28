use crate::tasks::dispatch::dispatch;
use crate::tasks::registry::CloseOnDrop;
use crate::tasks::{AdsRequest, Registry};
use std::io::ErrorKind;
use tcads_io::tokio::AmsReader;
use tokio::io::AsyncRead;
use tokio::sync::mpsc::{self, UnboundedReceiver as Receiver, UnboundedSender as Sender};
use tokio::task::JoinHandle;

/// Spawns a dedicated reader task that turns incoming frames into [`AdsRequest`]s.
///
/// The requests go to the user through the returned [`Receiver`]. The reader answers or drops
/// some frames itself, see [Frames the reader handles](crate::tasks#frames-the-reader-handles).
///
/// The task ends when the connection closes, when the router sends a `PortClose`, or when
/// the [`Receiver`] is dropped and the next request cannot be delivered.
pub struct AmsRequestReader;

impl AmsRequestReader {
    /// Spawns the reader task.
    ///
    /// Returns a [`Receiver`] for the requests and a [`JoinHandle`] that yields the error the
    /// task stopped with, or `Ok(())` if the connection closed normally.
    ///
    /// Requests are registered with `registry` as they arrive. The task closes it on the way
    /// out, which aborts every unanswered request and lets the writer task end.
    ///
    /// # Panics
    ///
    /// If called outside a Tokio runtime.
    pub fn spawn<R: AsyncRead + Unpin + Send + 'static>(
        registry: Registry,
        reader: AmsReader<R>,
    ) -> (Receiver<AdsRequest>, JoinHandle<crate::Result<()>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        // Wrapped here, so the registry closes even if the runtime never runs the task.
        let handle = tokio::spawn(Self::proc(CloseOnDrop(registry), reader, tx));
        (rx, handle)
    }

    async fn proc<R: AsyncRead + Unpin>(
        registry: CloseOnDrop,
        mut reader: AmsReader<R>,
        tx: Sender<AdsRequest>,
    ) -> crate::Result<()> {
        loop {
            let frame = match reader.read_frame().await {
                Ok(frame) => frame,
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(()),
                Err(e) => return Err(e.into()),
            };

            let deliver = |request| tx.send(request).map_err(|_| crate::Error::Disconnected);
            if dispatch(&frame, &registry.0, deliver)?.is_break() {
                return Ok(());
            }
        }
    }
}
