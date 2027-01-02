use super::subscribe::Feed;
use super::{Data, RawData, Request};
use tcads_core::{
    AdsDescribeError, AdsDeviceVersion, AdsReturnCode, AdsState, AdsType, AdsTypeSet, DeviceState,
};
use tcads_serde::Serialize;

/// The answer to a [`Request`], if it is no error. Only layers see it.
#[derive(Debug)]
#[non_exhaustive]
pub enum Response {
    /// A write, or a change of the state, succeeded.
    Done,
    /// The bytes that the client gets.
    Data(Vec<u8>),
    /// The state of this device.
    State(AdsState, DeviceState),
    /// The version and the name of this device.
    DeviceInfo(AdsDeviceVersion, String),
    /// The client has a subscription.
    Samples(Feed),
}

impl Response {
    /// Checks that the client has room for the data. `None` is for operations that do not read.
    pub(super) fn that_fits(self, length: Option<u32>) -> Result<Self, AdsReturnCode> {
        match (&self, length) {
            (Self::Data(data), Some(length)) if data.len() > length as usize => {
                Err(AdsReturnCode::AdsErrDeviceInvalidSize)
            }
            _ => Ok(self),
        }
    }
}

/// What a handler for [`read`](super::read) or [`read_write`](super::read_write) returns.
///
/// Implement it to return your own types.
#[diagnostic::on_unimplemented(
    message = "a handler that reads cannot return `{Self}`",
    note = "return `Data<T>` or `RawData`, or a `Result` with one of them and an `AdsReturnCode`"
)]
pub trait IntoAdsData {
    /// Turns it into the bytes that the client gets, or into an error.
    fn into_data(self, request: &Request) -> Result<Vec<u8>, AdsReturnCode>;

    /// How many bytes it has, if this is always the same. A subscription for fewer bytes is refused.
    fn length(_request: &Request) -> Option<usize> {
        None
    }

    /// Adds the PLC types that it needs. See
    /// [`FromAdsRequest::add_types`](super::FromAdsRequest::add_types).
    fn add_types(_types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
        Ok(())
    }
}

/// What a handler for [`write`](super::write) or
/// [`write_control`](super::AdsDeviceRouter::write_control) returns.
#[diagnostic::on_unimplemented(
    message = "a handler that writes cannot return `{Self}`",
    note = "return `()` or `Result<(), AdsReturnCode>`, because the client only gets a result"
)]
pub trait IntoWriteResult {
    /// Turns it into the result that the client gets.
    fn into_result(self) -> Result<(), AdsReturnCode>;
}

/// What a handler for [`read_state`](super::AdsDeviceRouter::read_state) returns.
#[diagnostic::on_unimplemented(
    message = "a handler for the state cannot return `{Self}`",
    note = "return `AdsState` or `(AdsState, DeviceState)`, or a `Result` with one of them and an `AdsReturnCode`"
)]
pub trait IntoAdsState {
    /// Turns it into the state that the client gets, or into an error.
    fn into_state(self) -> Result<(AdsState, DeviceState), AdsReturnCode>;
}

impl<T: AdsType + Serialize> IntoAdsData for Data<T> {
    fn into_data(self, request: &Request) -> Result<Vec<u8>, AdsReturnCode> {
        request.types.encode(&self.0)
    }

    fn length(request: &Request) -> Option<usize> {
        request.types.size_of::<T>()
    }

    fn add_types(types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
        types.add::<T>().map(drop)
    }
}

impl IntoAdsData for RawData {
    fn into_data(self, _request: &Request) -> Result<Vec<u8>, AdsReturnCode> {
        Ok(self.0)
    }
}

impl<T: IntoAdsData, E: Into<AdsReturnCode>> IntoAdsData for Result<T, E> {
    fn into_data(self, request: &Request) -> Result<Vec<u8>, AdsReturnCode> {
        self.map_err(Into::into)?.into_data(request)
    }

    fn length(request: &Request) -> Option<usize> {
        T::length(request)
    }

    fn add_types(types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
        T::add_types(types)
    }
}

impl IntoWriteResult for () {
    fn into_result(self) -> Result<(), AdsReturnCode> {
        Ok(())
    }
}

impl<E: Into<AdsReturnCode>> IntoWriteResult for Result<(), E> {
    fn into_result(self) -> Result<(), AdsReturnCode> {
        self.map_err(Into::into)
    }
}

impl IntoAdsState for AdsState {
    fn into_state(self) -> Result<(AdsState, DeviceState), AdsReturnCode> {
        Ok((self, 0))
    }
}

impl IntoAdsState for (AdsState, DeviceState) {
    fn into_state(self) -> Result<(AdsState, DeviceState), AdsReturnCode> {
        Ok(self)
    }
}

impl<T: IntoAdsState, E: Into<AdsReturnCode>> IntoAdsState for Result<T, E> {
    fn into_state(self) -> Result<(AdsState, DeviceState), AdsReturnCode> {
        self.map_err(Into::into)?.into_state()
    }
}
