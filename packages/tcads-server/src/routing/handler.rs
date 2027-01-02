use super::{FromAdsRequest, Request};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tcads_core::{AdsDescribeError, AdsReturnCode, AdsState, AdsTypeSet, DeviceState};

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

/// What goes back to the client, if it is no error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Done,
    Data(Vec<u8>),
    State(AdsState, DeviceState),
}

pub type Answer = Result<Reply, AdsReturnCode>;

/// A handler with its state. Handlers have different types, so this is where they become one.
pub type Endpoint =
    Arc<dyn Fn(Request) -> Pin<Box<dyn Future<Output = Answer> + Send>> + Send + Sync>;

type AddTypes = fn(&mut AdsTypeSet) -> Result<(), AdsDescribeError>;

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
        let bind = move |state: S| -> Endpoint {
            Arc::new(move |request| {
                let (handler, state) = (handler.clone(), state.clone());
                Box::pin(async move {
                    let output = handler.call(&request, &state).await?;
                    reply(output, &request)
                })
            })
        };
        Self {
            endpoint: Unbound::Waiting(Box::new(bind)),
            add_types: [H::add_types, add_types],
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
