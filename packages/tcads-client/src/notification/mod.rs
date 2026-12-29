pub mod channel;
pub mod guard;

use tcads_core::WindowsFileTime;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct AdsNotification<T = Vec<u8>> {
    timestamp: WindowsFileTime,
    value: T,
    #[serde(default)]
    missed: u64,
}

impl<T> AdsNotification<T> {
    pub const fn new(timestamp: WindowsFileTime, value: T) -> Self {
        Self {
            timestamp,
            value,
            missed: 0,
        }
    }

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

    pub const fn value(&self) -> &T {
        &self.value
    }

    pub fn into_value(self) -> T {
        self.value
    }

    pub fn into_parts(self) -> (WindowsFileTime, T) {
        (self.timestamp, self.value)
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> AdsNotification<U> {
        AdsNotification {
            timestamp: self.timestamp,
            value: f(self.value),
            missed: self.missed,
        }
    }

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
