use super::Request;
use std::future::{Future, ready};
use tcads_core::{
    AdsDescribeError, AdsNotificationAttrib, AdsReturnCode, AdsState, AdsType, AdsTypeSet, AmsAddr,
    DeviceState, IndexGroup, IndexOffset,
};
use tcads_serde::DeserializeOwned;

/// An argument of a handler, made from the request and the state of the router.
///
/// Implement it to use your own types as arguments. If it returns an error, the client gets that
/// error and the handler is not called.
///
/// # Example
///
/// Only lets clients on this computer use a handler.
///
/// ```
/// use tcads_server::core::AdsReturnCode;
/// use tcads_server::routing::{Data, FromAdsRequest, Request};
///
/// struct Local;
///
/// impl<S: Sync> FromAdsRequest<S> for Local {
///     async fn from_request(request: &Request, _state: &S) -> Result<Self, AdsReturnCode> {
///         if request.client().net_id() == request.server().net_id() {
///             Ok(Self)
///         } else {
///             Err(AdsReturnCode::AdsErrDeviceAccessDenied)
///         }
///     }
/// }
///
/// async fn set_setpoint(_: Local, Data(new): Data<f32>) {
///     println!("The new setpoint is {new}");
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be an argument of a handler with the state `{S}`",
    note = "values need a wrapper: `Data<T>` for what the client sent, `State<T>` for the state of the router"
)]
pub trait FromAdsRequest<S>: Sized {
    /// Makes the argument.
    fn from_request(
        request: &Request,
        state: &S,
    ) -> impl Future<Output = Result<Self, AdsReturnCode>> + Send;

    /// Adds the PLC types that it needs, so that [`serve`](super::serve) can report a mistake in
    /// them. Only needed if it has a [`Data`] inside: call the one of that `Data`.
    fn add_types(_types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
        Ok(())
    }
}

/// A value in the format of a PLC.
///
/// As an argument, it is what the client sent. As the result of a handler, it is what the client
/// gets.
///
/// `T` needs [`AdsType`], which says what its PLC type is, and `Deserialize` or `Serialize`. Numbers
/// and arrays have all of them. For your own structs and enums, derive them.
///
/// # Errors
///
/// The client gets `AdsErrDeviceInvalidSize` if it did not send exactly as many bytes as the PLC type
/// has, and `AdsErrDeviceInvalidData` if the bytes are not a valid `T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Data<T>(pub T);

/// Bytes, as they are. For data that has no PLC type.
///
/// As an argument, it is what the client sent. As the result of a handler, it is what the client
/// gets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawData(pub Vec<u8>);

/// A clone of the state that you passed to [`with_state`](super::AdsDeviceRouter::with_state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State<S>(pub S);

/// The address of the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Client(pub AmsAddr);

impl<S: Sync, T: AdsType + DeserializeOwned + Send> FromAdsRequest<S> for Data<T> {
    async fn from_request(request: &Request, _state: &S) -> Result<Self, AdsReturnCode> {
        request.types.decode(request.data()).map(Self)
    }

    fn add_types(types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
        types.add::<T>().map(drop)
    }
}

impl<S: Clone + Send + Sync> FromAdsRequest<S> for State<S> {
    async fn from_request(_request: &Request, state: &S) -> Result<Self, AdsReturnCode> {
        Ok(Self(state.clone()))
    }
}

/// Implements [`FromAdsRequest`] for what the request itself has. It is an error for an operation
/// that does not have it.
macro_rules! from_request {
    ($($type:ty: $get:expr),* $(,)?) => {$(
        impl<S> FromAdsRequest<S> for $type {
            fn from_request(
                request: &Request,
                _state: &S,
            ) -> impl Future<Output = Result<Self, AdsReturnCode>> + Send {
                let get: fn(&Request) -> Option<Self> = $get;
                ready(get(request).ok_or(AdsReturnCode::AdsErrDeviceError))
            }
        }
    )*};
}

from_request! {
    RawData: |request| Some(Self(request.data().to_vec())),
    Client: |request| Some(Self(request.client())),
    IndexGroup: |request| request.index_group(),
    IndexOffset: |request| request.index_offset(),
    AdsState: |request| request.requested_state().map(|(state, _)| state),
    (AdsState, DeviceState): |request| request.requested_state(),
    AdsNotificationAttrib: |request| request.attributes().cloned(),
    Option<AdsNotificationAttrib>: |request| Some(request.attributes().cloned()),
}
