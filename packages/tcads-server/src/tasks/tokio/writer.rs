use crate::tasks::outgoing::{MAX_WAITING, Outgoing, ends_connection, to_frames};
use tcads_io::tokio::AmsWriter;
use tokio::io::AsyncWrite;
use tokio::sync::mpsc::{self, UnboundedReceiver as Receiver, UnboundedSender as Sender};
use tokio::task::JoinHandle;

/// Spawns a dedicated writer task for serializing [AMS frames](tcads_core::AmsFrame) onto an async byte stream.
///
/// Frames are written in the order they are sent, so a `PortClose` queued after a response
/// goes out after it.
///
/// Everything that is already waiting is sent together, so a busy server makes fewer system calls.
/// Nothing waits for more to arrive.
///
/// Samples for the same client that are already waiting are packed into one frame, because
/// TwinCAT's router drops messages when too many arrive together.
///
/// The task ends when every [`Sender`] clone is dropped, when a write fails, or right after
/// writing a [`PortClose`](tcads_core::AmsCommand::PortClose) frame. After that, sending returns an error.
pub struct AmsResponseWriter;

impl AmsResponseWriter {
    /// Spawns the writer task and returns a [`Sender`] for queueing frames and a
    /// [`JoinHandle`] for waiting on the task.
    ///
    /// # Panics
    ///
    /// If called outside a Tokio runtime.
    pub fn spawn<W: AsyncWrite + Unpin + Send + 'static>(
        writer: AmsWriter<W>,
    ) -> (Sender<Outgoing>, JoinHandle<()>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let handle = tokio::spawn(Self::proc(writer, rx));
        (tx, handle)
    }

    async fn proc<W: AsyncWrite + Unpin>(mut writer: AmsWriter<W>, mut rx: Receiver<Outgoing>) {
        let mut waiting = Vec::new();
        while rx.recv_many(&mut waiting, MAX_WAITING).await > 0 {
            let frames = to_frames(waiting.drain(..));
            let is_last = ends_connection(&frames);
            if writer.write_frames(frames).await.is_err() || is_last {
                return;
            }
        }
    }
}
