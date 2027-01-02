use super::handler::Endpoint;
use super::{Request, Response};
use std::error::Error;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tcads_core::AdsReturnCode;
use tower_layer::Layer;
use tower_service::Service;

type BoxError = Box<dyn Error + Send + Sync>;
type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A [`Layer`] of `tower` that works in a router: code that runs around handlers, for example to log
/// requests or to check who sent them.
///
/// There are four places for a layer, and the same layers work in all of them:
///
/// | Place | Runs for |
/// |---|---|
/// | [`handler.layer(x)`](super::Handler::layer) | One operation of a route |
/// | [`Route::layer`](super::Route::layer) | All operations of a route |
/// | [`AdsDeviceRouter::layer`](super::AdsDeviceRouter::layer) on a router that you [`merge`](super::AdsDeviceRouter::merge) | The routes of this router |
/// | [`AdsDeviceRouter::layer`](super::AdsDeviceRouter::layer) on the router that you serve | Every request |
///
/// Each part of a sum command is a request of its own, and so passes the layers by itself. For a
/// subscription, they run once, when a client subscribes.
///
/// It is implemented for each layer whose service takes a [`Request`] and returns a [`Response`]. If
/// its error is an [`AdsReturnCode`], the client gets it. For all other errors, the client gets
/// `AdsErrDeviceError`.
///
/// # Example
///
/// Only lets clients on this computer write. `service_fn`, `layer_fn` and `ServiceExt` are from the
/// crate `tower`.
///
/// ```
/// use tcads_server::core::AdsReturnCode;
/// use tcads_server::routing::{AdsDeviceRouter, AdsLayer, Next, Operation, Request};
/// use tower::{ServiceExt, layer::layer_fn, service_fn};
///
/// fn local_writes() -> impl AdsLayer + Clone {
///     layer_fn(|next: Next| {
///         service_fn(move |request: Request| {
///             let next = next.clone();
///             async move {
///                 let local = request.client().net_id() == request.server().net_id();
///                 if request.operation() == Operation::Write && !local {
///                     return Err(AdsReturnCode::AdsErrDeviceAccessDenied);
///                 }
///                 next.oneshot(request).await
///             }
///         })
///     })
/// }
///
/// let app: AdsDeviceRouter = AdsDeviceRouter::new().layer(local_writes());
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a layer for requests of ADS clients",
    note = "it has to be a `tower` layer, and its service has to take a `Request` and return a `Response`"
)]
pub trait AdsLayer: Send + 'static {
    #[doc(hidden)]
    fn wrap(&self, endpoint: Endpoint) -> Endpoint;
}

impl<L> AdsLayer for L
where
    L: Layer<Next> + Send + 'static,
    L::Service: Service<Request, Response = Response, Error: Into<BoxError>, Future: Send>
        + Clone
        + Send
        + Sync
        + 'static,
{
    fn wrap(&self, endpoint: Endpoint) -> Endpoint {
        let service = self.layer(Next(endpoint));
        Arc::new(move |request| {
            let mut service = service.clone();
            Box::pin(async move {
                let ready = poll_fn(|cx| service.poll_ready(cx)).await;
                ready.map_err(return_code)?;
                service.call(request).await.map_err(return_code)
            })
        })
    }
}

/// Layers can have errors of their own, but a client always gets an ADS code.
fn return_code(error: impl Into<BoxError>) -> AdsReturnCode {
    match error.into().downcast_ref() {
        Some(code) => *code,
        None => AdsReturnCode::AdsErrDeviceError,
    }
}

/// What a layer calls to go on with a request: the layers inside of it, and then the handler.
#[derive(Clone)]
pub struct Next(Endpoint);

impl Service<Request> for Next {
    type Response = Response;
    type Error = AdsReturnCode;
    type Future = BoxFuture<Result<Response, AdsReturnCode>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), AdsReturnCode>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request) -> Self::Future {
        (self.0)(request)
    }
}

impl std::fmt::Debug for Next {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Next").finish_non_exhaustive()
    }
}

/// A layer that stops handlers that take too long. The client gets `AdsErrDeviceTimeout`.
///
/// A handler is stopped where it waits, so a write can be half done. Code that does not wait cannot be
/// stopped. A subscription only has to open in time, and then lasts as long as it likes.
///
/// # Example
///
/// ```
/// use std::time::Duration;
/// use tcads_server::routing::{AdsDeviceRouter, TimeoutLayer};
///
/// let app: AdsDeviceRouter =
///     AdsDeviceRouter::new().layer(TimeoutLayer::new(Duration::from_secs(5)));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct TimeoutLayer(Duration);

impl TimeoutLayer {
    /// Creates a layer that waits up to `timeout`.
    pub fn new(timeout: Duration) -> Self {
        Self(timeout)
    }
}

impl<S> Layer<S> for TimeoutLayer {
    type Service = Timeout<S>;

    fn layer(&self, inner: S) -> Timeout<S> {
        let timeout = self.0;
        Timeout { inner, timeout }
    }
}

/// The service of a [`TimeoutLayer`].
#[derive(Debug, Clone, Copy)]
pub struct Timeout<S> {
    inner: S,
    timeout: Duration,
}

impl<S, R> Service<R> for Timeout<S>
where
    S: Service<R, Error: Into<BoxError>, Future: Send + 'static>,
{
    type Response = S::Response;
    type Error = BoxError;
    type Future = BoxFuture<Result<S::Response, BoxError>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.inner.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, request: R) -> Self::Future {
        let answer = tokio::time::timeout(self.timeout, self.inner.call(request));
        Box::pin(async move {
            match answer.await {
                Ok(answer) => answer.map_err(Into::into),
                Err(_) => Err(AdsReturnCode::AdsErrDeviceTimeout.into()),
            }
        })
    }
}

/// Layers that wait for the router to be finished. The last one is the outermost.
#[derive(Default)]
pub struct Layers(Vec<Box<dyn FnOnce(Endpoint) -> Endpoint + Send>>);

impl Layers {
    pub fn push(&mut self, layer: impl AdsLayer) {
        self.0.push(Box::new(move |endpoint| layer.wrap(endpoint)));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn wrap(self, endpoint: Endpoint) -> Endpoint {
        let layers = self.0.into_iter();
        layers.fold(endpoint, |endpoint, layer| layer(endpoint))
    }
}
