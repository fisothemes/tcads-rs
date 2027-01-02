use super::{Address, Operation};
use tcads_core::AdsDescribeError;
use tcads_core::ads::AdsStringError;

/// A mistake in a router. [`serve`](super::serve) returns it before it answers the first request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SetupError {
    /// Every device has a name and a version. Set them with
    /// [`device_info`](super::AdsDeviceRouter::device_info).
    #[error("the router has no name and version, set them with `device_info`")]
    MissingDeviceInfo,
    /// A device name has up to 16 bytes in Windows-1252.
    #[error("invalid device name '{name}': {source}")]
    InvalidDeviceName {
        name: String,
        source: AdsStringError,
    },
    /// Two handlers for the same operation cover the same addresses.
    #[error("two handlers for {operation:?} overlap: {first} and {second}")]
    OverlappingRoutes {
        operation: Operation,
        first: Address,
        second: Address,
    },
    /// A router that was merged into another one sets something that only the outer one can have, such as
    /// `device_info`.
    #[error("a merged router must not use `{0}`, use it on the router that you serve")]
    SettingInGroup(&'static str),
    /// The range of a route has no index offsets, such as `5..5`.
    #[error("a route has an empty range: {0}")]
    EmptyRange(Address),
    /// The PLC type of a value cannot be described.
    #[error(transparent)]
    Type(#[from] AdsDescribeError),
}
