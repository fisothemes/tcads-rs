use crate::tasks::dispatch::dispatch;
use crate::tasks::registry::CloseOnDrop;
use crate::tasks::{AdsRequest, Registry};
use std::io::Read;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use tcads_io::blocking::AmsReader;

/// Spawns a dedicated reader thread that turns incoming frames into [`AdsRequest`]s.
///
/// The requests go to the user through the returned [`Receiver`]. The reader answers or drops
/// some frames itself, see [Frames the reader handles](crate::tasks#frames-the-reader-handles).
///
/// The thread exits when the connection closes, when the router sends a `PortClose`, or when
/// the [`Receiver`] is dropped and the next request cannot be delivered.
pub struct AmsRequestReader;

impl AmsRequestReader {
    /// Spawns the reader thread.
    ///
    /// Returns a [`Receiver`] for the requests and a [`JoinHandle`] that yields the error the
    /// thread stopped with, or `Ok(())` if the connection closed normally.
    ///
    /// Requests are registered with `registry` as they arrive. The thread closes it on the way
    /// out, which aborts every unanswered request and lets the writer thread exit.
    pub fn spawn<R: Read + Send + 'static>(
        registry: Registry,
        reader: AmsReader<R>,
    ) -> (Receiver<AdsRequest>, JoinHandle<crate::Result<()>>) {
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("tcads-reader".into())
            .stack_size(super::STACK_SIZE)
            .spawn(move || {
                let registry = CloseOnDrop(registry);

                for result in reader.incoming() {
                    let deliver = |request| Ok(tx.send(request)?);
                    if dispatch(&result?, &registry.0, deliver)?.is_break() {
                        break;
                    }
                }

                Ok(())
            })
            .expect("failed to start the reader thread");

        (rx, handle)
    }
}
