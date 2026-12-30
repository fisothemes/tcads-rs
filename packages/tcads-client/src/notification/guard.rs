//! RAII notification handle guards.
//!
//! A [`NotificationGuard`](blocking::NotificationGuard) wraps a
//! [`AdsNotificationHandle`] and automatically calls [`delete_notification`](crate::devices::blocking::AdsDevice::delete_notification)
//! when dropped, ensuring notification handles are always cleaned up on the router.

use tcads_core::{AdsNotificationHandle, AmsAddr};

#[cfg(feature = "blocking")]
pub mod blocking {
    use super::*;
    use crate::devices::blocking::AdsDevice;

    /// RAII guard for a blocking ADS notification handle.
    ///
    /// Calls [`delete_notification`](AdsDevice::delete_notification)
    /// synchronously when dropped.
    #[derive(Debug, Clone)]
    pub struct NotificationGuard {
        handle: AdsNotificationHandle,
        target: AmsAddr,
        device: AdsDevice,
        cancelled: bool,
    }

    impl NotificationGuard {
        /// Creates a new instance of the [`NotificationGuard`]
        pub fn new(handle: AdsNotificationHandle, target: AmsAddr, device: AdsDevice) -> Self {
            Self {
                handle,
                target,
                device,
                cancelled: false,
            }
        }

        /// Returns the notification handle.
        pub fn handle(&self) -> AdsNotificationHandle {
            self.handle
        }

        /// Returns the AMS Address of the target device.
        pub fn target(&self) -> AmsAddr {
            self.target
        }

        /// Returns a reference to the underlying [`AdsDevice`].
        pub fn device(&self) -> &AdsDevice {
            &self.device
        }

        /// Explicitly deletes the notification, returning any error from the router.
        ///
        /// Unlike letting the guard drop, the result is not discarded. Marks the guard as
        /// cancelled first, so the subsequent `Drop` is a no-op rather than deleting the
        /// same (now-invalid) handle a second time.
        pub fn cancel(mut self) -> crate::Result<()> {
            self.cancelled = true;
            self.device.delete_notification(self.target, self.handle)
        }
    }

    impl Drop for NotificationGuard {
        fn drop(&mut self) {
            if self.cancelled {
                return;
            }
            let _ = self.device.delete_notification(self.target, self.handle);
        }
    }
}

#[cfg(feature = "tokio")]
pub mod tokio {
    use super::*;
    use crate::devices::tokio::AdsDevice;
    use ::tokio as tokio_rt;

    /// RAII guard for a tokio ADS notification handle.
    ///
    /// Attempts to call [`delete_notification`](AdsDevice::delete_notification)
    /// when dropped by spawning a task on the current tokio runtime. If no runtime
    /// is available, the clean-up is skipped and the router will clean up the handle
    /// when the connection closes.
    #[derive(Debug, Clone)]
    pub struct NotificationGuard {
        handle: AdsNotificationHandle,
        target: AmsAddr,
        device: AdsDevice,
        cancelled: bool,
    }

    impl NotificationGuard {
        /// Creates a new instance of the [`NotificationGuard`]
        pub fn new(handle: AdsNotificationHandle, target: AmsAddr, device: AdsDevice) -> Self {
            Self {
                handle,
                target,
                device,
                cancelled: false,
            }
        }

        /// Returns the notification handle.
        pub fn handle(&self) -> AdsNotificationHandle {
            self.handle
        }

        /// Returns the AMS Address of the target device.
        pub fn target(&self) -> AmsAddr {
            self.target
        }

        /// Returns a reference to the underlying [`AdsDevice`].
        pub fn device(&self) -> &AdsDevice {
            &self.device
        }

        /// Explicitly deletes the notification, returning any error from the router.
        ///
        /// Unlike letting the guard drop, the result is not discarded, and clean-up runs
        /// immediately on the current task rather than being spawned separately. Marks the
        /// guard as cancelled first, so the subsequent `Drop` is a no-op rather than
        /// deleting the same (now-invalid) handle a second time.
        pub async fn cancel(mut self) -> crate::Result<()> {
            self.cancelled = true;
            self.device
                .delete_notification(self.target, self.handle)
                .await
        }
    }

    impl Drop for NotificationGuard {
        fn drop(&mut self) {
            if self.cancelled {
                return;
            }

            let device = self.device.clone();
            let target = self.target;
            let handle = self.handle;

            if let Ok(rt) = tokio_rt::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let _ = device.delete_notification(target, handle).await;
                });
            }
            // No runtime context, this is best-effort at best, router cleans up on connection close
            // anyway. 100% safe to ignore.
        }
    }
}

#[cfg(all(test, feature = "blocking"))]
mod tests {
    use super::blocking::NotificationGuard;
    use super::*;
    use crate::devices::blocking::AdsDevice;
    use std::io::pipe;
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use tcads_core::AdsReturnCode;
    use tcads_core::protocol::{
        AdsDeleteDeviceNotificationRequest, AdsDeleteDeviceNotificationResponse,
    };
    use tcads_io::blocking::{AmsReader, AmsWriter};

    /// A guard for handle 5, and a thread that answers with `code` and collects the handles that
    /// were deleted.
    fn guard(code: AdsReturnCode) -> (NotificationGuard, JoinHandle<Vec<u32>>) {
        let (from_client, to_server) = pipe().unwrap();
        let (from_server, to_client) = pipe().unwrap();
        let server = thread::spawn(move || {
            let mut writer = AmsWriter::new(to_client);
            let mut deleted = Vec::new();
            for frame in AmsReader::new(from_client).incoming() {
                let Ok(request) = AdsDeleteDeviceNotificationRequest::try_from(&frame.unwrap())
                else {
                    break; // The client closes its port at the end.
                };
                deleted.push(request.handle().as_u32());
                let header = request.header();
                let response = AdsDeleteDeviceNotificationResponse::new(
                    *header.source(),
                    *header.target(),
                    header.invoke_id(),
                    code,
                );
                writer.write_frame(&response.into_frame()).unwrap();
            }
            deleted
        });

        let device = AdsDevice::new(
            AmsReader::new(from_server),
            AmsWriter::new(to_server),
            "1.2.3.4.1.1:33000".parse().unwrap(),
            Duration::from_secs(5),
        );
        let target = "1.2.3.4.1.1:851".parse().unwrap();
        let guard = NotificationGuard::new(AdsNotificationHandle::new(5), target, device);
        (guard, server)
    }

    #[test]
    fn dropping_the_guard_deletes_the_subscription() {
        let (guard, server) = guard(AdsReturnCode::Ok);
        assert_eq!(guard.handle(), AdsNotificationHandle::new(5));
        drop(guard);
        assert_eq!(server.join().unwrap(), [5]);
    }

    #[test]
    fn cancel_deletes_the_subscription_only_once() {
        let (guard, server) = guard(AdsReturnCode::Ok);
        guard.cancel().unwrap();
        assert_eq!(server.join().unwrap(), [5]);
    }

    #[test]
    fn cancel_returns_the_error_of_the_device() {
        let code = AdsReturnCode::AdsErrDeviceNotifyHndInvalid;
        let (guard, server) = guard(code);
        assert!(matches!(guard.cancel(), Err(crate::Error::AdsReturnCode(c)) if c == code));
        assert_eq!(server.join().unwrap(), [5]);
    }
}
