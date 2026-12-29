use crate::tasks::outgoing::{MAX_WAITING, Outgoing, to_frames};
use std::io::Write;
use std::iter;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use tcads_core::AmsCommand;
use tcads_io::blocking::AmsWriter;

/// Spawns a dedicated writer thread for serializing [AMS frames](tcads_core::AmsFrame) onto a byte stream.
///
/// Frames are written in the order they are sent, so a `PortClose` queued after a response
/// goes out after it.
///
/// Samples for the same client that are already waiting are packed into one frame, because
/// TwinCAT's router drops messages when too many arrive together. A sample never waits for another
/// one to arrive.
///
/// The thread exits when every [`Sender`] clone is dropped, when a write fails, or right after
/// writing a [`PortClose`](AmsCommand::PortClose) frame. After that, sending returns an error.
pub struct AmsResponseWriter;

impl AmsResponseWriter {
    /// Spawns the writer thread and returns a [`Sender`] for queueing frames and a
    /// [`JoinHandle`] for waiting on the thread.
    pub fn spawn<W: Write + Send + 'static>(
        mut writer: AmsWriter<W>,
    ) -> (Sender<Outgoing>, JoinHandle<()>) {
        let (tx, rx) = mpsc::channel::<Outgoing>();

        let handle = thread::Builder::new()
            .name("tcads-writer".into())
            .stack_size(super::STACK_SIZE)
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let waiting = rx.try_iter().take(MAX_WAITING - 1);
                    for frame in to_frames(iter::once(first).chain(waiting)) {
                        let is_close = frame.header().command() == AmsCommand::PortClose;
                        if writer.write_frame(&frame).is_err() || is_close {
                            return;
                        }
                    }
                }
            })
            .expect("failed to start the writer thread");

        (tx, handle)
    }
}
