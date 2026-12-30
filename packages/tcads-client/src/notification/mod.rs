pub mod channel;
pub mod guard;

use tcads_core::WindowsFileTime;

/// A value that a device sent, with the time at which it was sampled.
///
/// # Example
///
/// Fields can be added in a later version, so end the pattern with `..`.
///
/// ```
/// use tcads_client::AdsNotification;
///
/// fn print(notification: AdsNotification<u32>) {
///     let AdsNotification { timestamp, value, .. } = notification;
///     println!("{timestamp}: {value}");
/// }
/// ```
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[non_exhaustive]
pub struct AdsNotification<T = Vec<u8>> {
    /// When the device sampled the value.
    pub timestamp: WindowsFileTime,
    /// The value.
    pub value: T,
    /// How many samples were dropped right before this one. See [`missed`](Self::missed).
    #[serde(default)]
    pub missed: u64,
}

impl<T> AdsNotification<T> {
    /// Creates a notification, with no samples missed before it.
    pub const fn new(timestamp: WindowsFileTime, value: T) -> Self {
        Self {
            timestamp,
            value,
            missed: 0,
        }
    }

    /// When the device sampled the value.
    pub const fn timestamp(&self) -> WindowsFileTime {
        self.timestamp
    }

    /// How many samples were dropped right before this one, because you read too slowly.
    ///
    /// Only counts samples that this client dropped, so 0 does not promise that you got every
    /// sample. TwinCAT's router can drop samples too, and nothing tells the client about those. Look
    /// for `MailboxFull` warnings in TwinCAT's log.
    pub const fn missed(&self) -> u64 {
        self.missed
    }

    /// Replaces how many samples were dropped before this one.
    pub(crate) fn with_missed(mut self, missed: u64) -> Self {
        self.missed = missed;
        self
    }

    /// Returns a reference to the value.
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Returns the value.
    pub fn into_value(self) -> T {
        self.value
    }

    /// Returns the timestamp and the value, but not how many samples were [`missed`](Self::missed).
    pub fn into_parts(self) -> (WindowsFileTime, T) {
        (self.timestamp, self.value)
    }

    /// Converts the value, and keeps the rest.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> AdsNotification<U> {
        AdsNotification {
            timestamp: self.timestamp,
            value: f(self.value),
            missed: self.missed,
        }
    }

    /// Converts the value with a function that can fail, and keeps the rest.
    pub fn try_map<U, E>(self, f: impl FnOnce(T) -> Result<U, E>) -> Result<AdsNotification<U>, E> {
        Ok(AdsNotification {
            timestamp: self.timestamp,
            value: f(self.value)?,
            missed: self.missed,
        })
    }
}

impl<T> AsRef<T> for AdsNotification<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

impl<T> From<(WindowsFileTime, T)> for AdsNotification<T> {
    fn from((timestamp, value): (WindowsFileTime, T)) -> Self {
        Self::new(timestamp, value)
    }
}

impl<T> From<AdsNotification<T>> for (WindowsFileTime, T) {
    fn from(n: AdsNotification<T>) -> Self {
        (n.timestamp, n.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification() -> AdsNotification<u32> {
        AdsNotification::new(WindowsFileTime::from_raw(7), 42).with_missed(3)
    }

    #[test]
    fn a_new_notification_has_missed_nothing() {
        assert_eq!(AdsNotification::new(WindowsFileTime::now(), 1).missed, 0);
        assert_eq!(AdsNotification::from((WindowsFileTime::now(), 1)).missed, 0);
    }

    #[test]
    fn the_methods_return_the_fields() {
        let AdsNotification {
            timestamp,
            value,
            missed,
        } = notification();

        assert_eq!(notification().timestamp(), timestamp);
        assert_eq!(notification().value(), &value);
        assert_eq!(notification().as_ref(), &value);
        assert_eq!(notification().into_value(), value);
        assert_eq!(notification().into_parts(), (timestamp, value));
        assert_eq!(notification().missed(), missed);
    }

    #[test]
    fn map_keeps_the_rest() {
        let text = notification().map(|value| value.to_string());
        assert_eq!(text.value, "42");
        assert_eq!(text.timestamp, WindowsFileTime::from_raw(7));
        assert_eq!(text.missed, 3);
    }

    #[test]
    fn try_map_keeps_the_rest_or_returns_the_error() {
        let small = notification().try_map(u8::try_from).unwrap();
        assert_eq!((small.value, small.missed), (42, 3));

        let large = AdsNotification::new(WindowsFileTime::now(), 300u32);
        assert!(large.try_map(u8::try_from).is_err());
    }

    /// `missed` was added later, so saved notifications may not have it.
    #[test]
    fn missed_is_optional_when_loading() {
        let mut saved = serde_json::to_value(notification()).unwrap();
        assert_eq!(saved["missed"], 3);

        saved.as_object_mut().unwrap().remove("missed");
        let loaded: AdsNotification<u32> = serde_json::from_value(saved).unwrap();
        assert_eq!((loaded.value, loaded.missed), (42, 0));
    }
}
