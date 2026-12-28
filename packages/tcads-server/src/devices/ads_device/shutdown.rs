//! Shutting a device down, the same way for blocking and Tokio.

use crate::tasks::Registry;
use std::fmt;
use tcads_core::AmsPort;

/// Shuts an `AdsDevice` down from anywhere. Cheap to clone.
///
/// Get one from its `shutdown_token` method. Calling [`shutdown`](Self::shutdown) more than
/// once, or after the connection has already ended, does nothing.
///
/// Keeping a token alive, for example in a Ctrl-C handler, does not keep the connection or its
/// threads alive.
///
/// # Example
///
/// ```no_run
/// use std::thread;
/// use tcads_server::devices::blocking::AdsDevice;
///
/// let server = AdsDevice::bind(26777, None)?;
///
/// // Stop the server when Enter is pressed.
/// let token = server.shutdown_token();
/// thread::spawn(move || {
///     let _ = std::io::stdin().read_line(&mut String::new());
///     token.shutdown();
/// });
///
/// for request in server.incoming() {
///     // ...
/// #   drop(request);
/// }
/// server.join()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct ShutdownToken {
    registry: Registry,
    port: AmsPort,
}

impl ShutdownToken {
    pub(super) fn new(registry: Registry, port: AmsPort) -> Self {
        Self { registry, port }
    }

    /// Sends a `PortClose` to the router. It is queued behind any responses already given, so
    /// those still go out first.
    pub fn shutdown(&self) {
        self.registry.shutdown(self.port);
    }
}

impl fmt::Debug for ShutdownToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShutdownToken")
            .field("port", &self.port)
            .finish()
    }
}

/// Shuts the device down when it is dropped.
///
/// A field instead of `impl Drop for AdsDevice`, because `AdsDevice::join` moves the thread
/// handles out, which a type with its own `Drop` does not allow.
pub(super) struct ShutdownOnDrop(pub ShutdownToken);

impl Drop for ShutdownOnDrop {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}
