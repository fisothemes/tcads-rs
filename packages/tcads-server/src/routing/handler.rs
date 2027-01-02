use super::{AdsLayer, FromAdsRequest, Request, Response};
use std::fmt;
use std::future::{Future, poll_fn};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::Poll;
use tcads_core::{AdsDescribeError, AdsReturnCode, AdsTypeSet};

/// An async function that handles requests.
///
/// It is implemented for async functions and closures with up to 8 arguments that implement
/// [`FromAdsRequest`]. `M` is the tuple of these arguments. It only helps the compiler, so you never
/// have to write it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a handler for a router with the state `{S}`",
    note = "a handler is an async function, and each argument implements `FromAdsRequest<{S}>`"
)]
pub trait Handler<M, S>: Clone + Send + Sync + Sized + 'static {
    /// What the function returns.
    type Output: Send + 'static;

    /// Makes the arguments and calls the function.
    fn call(
        self,
        request: &Request,
        state: &S,
    ) -> impl Future<Output = Result<Self::Output, AdsReturnCode>> + Send;

    /// Adds the PLC types of the arguments.
    fn add_types(types: &mut AdsTypeSet) -> Result<(), AdsDescribeError>;

    /// Adds a layer that only runs for this handler. See [`AdsLayer`].
    ///
    /// ```
    /// use std::time::Duration;
    /// use tcads_server::routing::{AdsDeviceRouter, Data, Handler, TimeoutLayer, read};
    ///
    /// # async fn setpoint() -> Data<f32> { Data(180.0) }
    /// # async fn set_setpoint(Data(_): Data<f32>) {}
    /// let timeout = TimeoutLayer::new(Duration::from_secs(1));
    /// let app: AdsDeviceRouter = AdsDeviceRouter::new()
    ///     .route((0x1000, 4), read(setpoint).write(set_setpoint.layer(timeout)));
    /// ```
    fn layer<L: AdsLayer + Clone + Sync>(self, layer: L) -> Layered<Self, L, M, S> {
        Layered {
            handler: self,
            layer,
            _types: PhantomData,
        }
    }

    /// Puts the layers of this handler around it.
    #[doc(hidden)]
    fn wrap(&self, endpoint: Endpoint) -> Endpoint {
        endpoint
    }
}

/// A handler with a layer, from [`Handler::layer`].
pub struct Layered<H, L, M, S> {
    handler: H,
    layer: L,
    _types: PhantomData<fn(S) -> M>,
}

impl<H: Clone, L: Clone, M, S> Clone for Layered<H, L, M, S> {
    fn clone(&self) -> Self {
        Self {
            handler: self.handler.clone(),
            layer: self.layer.clone(),
            _types: PhantomData,
        }
    }
}

impl<H, L, M, S> fmt::Debug for Layered<H, L, M, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Layered").finish_non_exhaustive()
    }
}

impl<H, L, M, S> Handler<M, S> for Layered<H, L, M, S>
where
    H: Handler<M, S>,
    L: AdsLayer + Clone + Sync,
    M: 'static,
    S: Sync + 'static,
{
    type Output = H::Output;

    fn call(
        self,
        request: &Request,
        state: &S,
    ) -> impl Future<Output = Result<H::Output, AdsReturnCode>> + Send {
        self.handler.call(request, state)
    }

    fn add_types(types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
        H::add_types(types)
    }

    fn wrap(&self, endpoint: Endpoint) -> Endpoint {
        self.layer.wrap(self.handler.wrap(endpoint))
    }
}

macro_rules! handler {
    ($($arg:ident)*) => {
        impl<F, Fut, S, $($arg,)*> Handler<($($arg,)*), S> for F
        where
            F: FnOnce($($arg),*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output: Send + 'static> + Send,
            S: Sync,
            $($arg: FromAdsRequest<S> + Send,)*
        {
            type Output = Fut::Output;

            #[allow(non_snake_case, unused_variables)]
            async fn call(self, request: &Request, state: &S) -> Result<Fut::Output, AdsReturnCode> {
                $(let $arg = $arg::from_request(request, state).await?;)*
                Ok(self($($arg),*).await)
            }

            #[allow(unused_variables)]
            fn add_types(types: &mut AdsTypeSet) -> Result<(), AdsDescribeError> {
                $($arg::add_types(types)?;)*
                Ok(())
            }
        }
    };
}

handler!();
handler!(A1);
handler!(A1 A2);
handler!(A1 A2 A3);
handler!(A1 A2 A3 A4);
handler!(A1 A2 A3 A4 A5);
handler!(A1 A2 A3 A4 A5 A6);
handler!(A1 A2 A3 A4 A5 A6 A7);
handler!(A1 A2 A3 A4 A5 A6 A7 A8);

pub type Answer = Result<Response, AdsReturnCode>;

/// A handler with its state. Handlers have different types, so this is where they become one.
pub type Endpoint = Arc<dyn Fn(Request) -> Running + Send + Sync>;

pub type Running = Pin<Box<dyn Future<Output = Answer> + Send>>;

pub type AddTypes = fn(&mut AdsTypeSet) -> Result<(), AdsDescribeError>;

/// A handler that may still wait for its state.
pub struct Action<S> {
    endpoint: Unbound<S>,
    add_types: [AddTypes; 2],
}

enum Unbound<S> {
    Waiting(Box<dyn FnOnce(S) -> Endpoint + Send>),
    Ready(Endpoint),
}

impl<S: Clone + Send + Sync + 'static> Action<S> {
    /// `reply` turns what the handler returns into the answer, and `add_types` adds its types.
    pub fn new<H: Handler<M, S>, M>(
        handler: H,
        reply: fn(H::Output, &Request) -> Answer,
        add_types: AddTypes,
    ) -> Self {
        let wrap = handler.clone();
        let call = move |request: Request, state: S| {
            let handler = handler.clone();
            async move {
                let response = reply(handler.call(&request, &state).await?, &request)?;
                response.that_fits(request.length)
            }
        };
        let types = [H::add_types, add_types];
        Self::from_fn(call, move |endpoint| wrap.wrap(endpoint), types)
    }

    /// `wrap` puts the layers of the handler around it.
    pub fn from_fn<F, Fut>(
        call: F,
        wrap: impl FnOnce(Endpoint) -> Endpoint + Send + 'static,
        add_types: [AddTypes; 2],
    ) -> Self
    where
        F: Fn(Request, S) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Answer> + Send + 'static,
    {
        let bind = |state: S| -> Endpoint {
            let call = Arc::new(call);
            wrap(Arc::new(move |request| {
                let (call, state) = (call.clone(), state.clone());
                // The layers see a panic as an error.
                Box::pin(catch_panic(async move { call(request, state).await }))
            }))
        };
        Self {
            endpoint: Unbound::Waiting(Box::new(bind)),
            add_types,
        }
    }
}

impl<S> Action<S> {
    pub fn with_state<S2>(self, state: S) -> Action<S2> {
        Action {
            endpoint: Unbound::Ready(match self.endpoint {
                Unbound::Waiting(bind) => bind(state),
                Unbound::Ready(endpoint) => endpoint,
            }),
            add_types: self.add_types,
        }
    }
}

impl Action<()> {
    pub fn finish(self, types: &mut AdsTypeSet) -> Result<Endpoint, AdsDescribeError> {
        for add in self.add_types {
            add(types)?;
        }
        Ok(match self.endpoint {
            Unbound::Waiting(bind) => bind(()),
            Unbound::Ready(endpoint) => endpoint,
        })
    }
}

/// Turns a panic into an error.
pub async fn catch_panic(answer: impl Future<Output = Answer>) -> Answer {
    let mut answer = pin!(answer);
    poll_fn(|cx| {
        let poll = catch_unwind(AssertUnwindSafe(|| answer.as_mut().poll(cx)));
        poll.unwrap_or(Poll::Ready(Err(AdsReturnCode::AdsErrDeviceSrvNotSupp)))
    })
    .await
}
