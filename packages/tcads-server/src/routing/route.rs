use super::handler::Action;
use super::layer::Layers;
use super::{AdsLayer, Handler, IntoAdsData, IntoWriteResult, Operation, Response, Subscribe};
use std::fmt;

/// The handlers of one address, one for each operation. Make one with [`read`], [`write`](fn@write) or
/// [`read_write`], and add more with the methods of the same names.
///
/// ```
/// # use tcads_server::routing::{AdsDeviceRouter, Data, read};
/// # async fn setpoint() -> Data<f32> { Data(180.0) }
/// # async fn set_setpoint(Data(_): Data<f32>) {}
/// # const OVEN: u32 = 0x1000;
/// # let app: AdsDeviceRouter = AdsDeviceRouter::new()
/// .route((OVEN, 4), read(setpoint).write(set_setpoint))
/// # ;
/// ```
#[must_use = "a route does nothing until it is added to a router"]
pub struct Route<S = ()> {
    pub(super) actions: Vec<(Operation, Action<S>)>,
    pub(super) layers: Layers,
    pub(super) concurrent: bool,
}

/// Calls `handler` if a client reads.
pub fn read<H, M, S>(handler: H) -> Route<S>
where
    H: Handler<M, S, Output: IntoAdsData>,
    S: Clone + Send + Sync + 'static,
{
    Route::new().read(handler)
}

/// Calls `handler` if a client writes.
pub fn write<H, M, S>(handler: H) -> Route<S>
where
    H: Handler<M, S, Output: IntoWriteResult>,
    S: Clone + Send + Sync + 'static,
{
    Route::new().write(handler)
}

/// Calls `handler` if a client sends data and asks for data back in the same request.
pub fn read_write<H, M, S>(handler: H) -> Route<S>
where
    H: Handler<M, S, Output: IntoAdsData>,
    S: Clone + Send + Sync + 'static,
{
    Route::new().read_write(handler)
}

/// Lets clients subscribe to `source`. See [`Route::subscribe`].
pub fn subscribe<T, M, S>(source: T) -> Route<S>
where
    T: Subscribe<M, S>,
    S: Clone + Send + Sync + 'static,
{
    Route::new().subscribe(source)
}

impl<S> Route<S> {
    fn new() -> Self {
        Self {
            actions: Vec::new(),
            layers: Layers::default(),
            concurrent: false,
        }
    }

    /// Handles requests for this route at the same time as others of the same client.
    ///
    /// Without it, the requests of a client wait for each other, as on a PLC. Use it for handlers that
    /// take long and do not depend on the order.
    ///
    /// The parts of a sum command are always handled one after the other.
    pub fn concurrent(mut self) -> Self {
        self.concurrent = true;
        self
    }

    /// Adds a layer for all operations of this route. See [`AdsLayer`].
    ///
    /// It also runs for handlers that you add afterwards. If there are several layers, the last one sees
    /// a request first.
    pub fn layer(mut self, layer: impl AdsLayer) -> Self {
        self.layers.push(layer);
        self
    }

    pub(super) fn with_state<S2>(self, state: &S) -> Route<S2>
    where
        S: Clone,
    {
        let actions = self.actions.into_iter();
        Route {
            actions: actions
                .map(|(operation, action)| (operation, action.with_state(state.clone())))
                .collect(),
            layers: self.layers,
            concurrent: self.concurrent,
        }
    }
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    /// Calls `handler` if a client reads.
    pub fn read<H, M>(self, handler: H) -> Self
    where
        H: Handler<M, S, Output: IntoAdsData>,
    {
        self.on_data(Operation::Read, handler)
    }

    /// Calls `handler` if a client writes.
    pub fn write<H, M>(mut self, handler: H) -> Self
    where
        H: Handler<M, S, Output: IntoWriteResult>,
    {
        self.actions.push((Operation::Write, on_write(handler)));
        self
    }

    /// Calls `handler` if a client sends data and asks for data back in the same request.
    pub fn read_write<H, M>(self, handler: H) -> Self
    where
        H: Handler<M, S, Output: IntoAdsData>,
    {
        self.on_data(Operation::ReadWrite, handler)
    }

    /// Lets clients subscribe to `source`: [`poll(handler)`](super::poll), or a handler that returns
    /// [`Samples`](super::Samples). Without it, they get `AdsErrDeviceSrvNotSupp`.
    ///
    /// The first value is sent at once. Each value is sent as soon as it is there, so the longest delay
    /// that the client allows has no effect.
    pub fn subscribe<T, M>(mut self, source: T) -> Self
    where
        T: Subscribe<M, S>,
    {
        let layered = source.clone();
        let open = move |request, state| {
            let source = source.clone();
            async move { source.open(request, state).await.map(Response::Samples) }
        };
        let wrap = move |endpoint| layered.wrap(endpoint);
        let action = Action::from_fn(open, wrap, T::add_types());
        self.actions.push((Operation::Subscribe, action));
        self
    }

    fn on_data<H, M>(mut self, operation: Operation, handler: H) -> Self
    where
        H: Handler<M, S, Output: IntoAdsData>,
    {
        let action = Action::new(
            handler,
            |output, request| output.into_data(request).map(Response::Data),
            H::Output::add_types,
        );
        self.actions.push((operation, action));
        self
    }
}

pub(super) fn on_write<H, M, S>(handler: H) -> Action<S>
where
    H: Handler<M, S, Output: IntoWriteResult>,
    S: Clone + Send + Sync + 'static,
{
    Action::new(
        handler,
        |output, _| output.into_result().map(|()| Response::Done),
        |_| Ok(()),
    )
}

impl<S> fmt::Debug for Route<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let operations: Vec<_> = self
            .actions
            .iter()
            .map(|(operation, _)| operation)
            .collect();
        f.debug_struct("Route")
            .field("operations", &operations)
            .field("concurrent", &self.concurrent)
            .finish()
    }
}
