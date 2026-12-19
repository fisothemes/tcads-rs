use std::io::Write;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use tcads_core::{AmsCommand, AmsFrame};
use tcads_io::blocking::AmsWriter;

/// Spawns a dedicated writer thread for serializing [AMS frames](AmsFrame) onto a byte stream.
///
/// Frames are written in the order they are sent, so a `PortClose` queued after a response
/// goes out after it.
///
/// The thread exits when every [`Sender`] clone is dropped, when a write fails, or right after
/// writing a [`PortClose`](AmsCommand::PortClose) frame. After that, sending returns an error.
pub struct AmsResponseWriter;

impl AmsResponseWriter {
    /// Spawns the writer thread and returns a [`Sender`] for queueing frames and a
    /// [`JoinHandle`] for waiting on the thread.
    pub fn spawn<W: Write + Send + 'static>(
        mut writer: AmsWriter<W>,
    ) -> (Sender<AmsFrame>, JoinHandle<()>) {
        let (tx, rx) = mpsc::channel::<AmsFrame>();

        let handle = thread::spawn(move || {
            while let Ok(frame) = rx.recv() {
                let is_close = frame.header().command() == AmsCommand::PortClose;
                if writer.write_frame(&frame).is_err() || is_close {
                    break;
                }
            }
        });

        (tx, handle)
    }
}
