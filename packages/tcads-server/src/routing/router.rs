use super::app::{App, Device, dispatch};
use super::handler::Action;
use super::layer::Layers;
use super::route::on_write;
use super::table::{Leaf, Table};
use super::types::Types;
use super::{
    Address, AdsLayer, Handler, IntoAdsState, IntoWriteResult, Response, Route, SetupError,
};
use std::fmt;
use std::sync::Arc;
use tcads_core::ads::AdsString;
use tcads_core::{AdsDeviceVersion, AdsTypeSet, AdsTypeTarget};

/// Maps index groups and offsets to handlers. Run it with [`serve`](super::serve).
///
/// It also answers the questions that every ADS device gets: its name and version, and its state.
///
/// `S` is the state that handlers still wait for. [`with_state`](Self::with_state) provides it, and
/// `serve` takes a router that waits for nothing.
///
/// See the [module](super) for an example.
#[must_use = "a router does nothing until it is served"]
pub struct AdsDeviceRouter<S = ()> {
    routes: Vec<(Address, Route<S>)>,
    groups: Vec<AdsDeviceRouter<S>>,
    layers: Layers,
    device_info: Option<(String, AdsDeviceVersion)>,
    read_state: Option<Action<S>>,
    write_control: Option<Action<S>>,
    target: Option<AdsTypeTarget>,
}

impl<S> AdsDeviceRouter<S> {
    /// Creates a router without routes.
    pub fn new() -> Self {
        Self {
            routes: Vec::new(),
            groups: Vec::new(),
            layers: Layers::default(),
            device_info: None,
            read_state: None,
            write_control: None,
            target: None,
        }
    }

    /// Sets the name and the version that clients see. Every router needs them.
    ///
    /// The name has up to 16 bytes in Windows-1252. [`serve`](super::serve) checks it.
    pub fn device_info(
        mut self,
        name: impl Into<String>,
        version: impl Into<AdsDeviceVersion>,
    ) -> Self {
        self.device_info = Some((name.into(), version.into()));
        self
    }

    /// Adds handlers for an [`Address`]: one index offset, a range of them, or a whole index group.
    ///
    /// Instead of handlers, it also takes a [`Variable`](super::Variable).
    ///
    /// You can add several routes for an address, as long as they have different operations.
    pub fn route(mut self, address: impl Into<Address>, route: impl Into<Route<S>>) -> Self {
        self.routes.push((address.into(), route.into()));
        self
    }

    /// Adds the routes of `group`, with their layers. Use it to put a layer around some of your routes.
    ///
    /// A device has only one name, state and target, so they belong to the router that you serve. It is a
    /// [`SetupError`] if `group` has them.
    ///
    /// # Example
    ///
    /// Everyone can read the setpoint, and only operators can change it. An address can be in two
    /// groups, as long as it has different operations there.
    ///
    /// ```
    /// # use tcads_server::routing::{AdsDeviceRouter, AdsLayer, Data, TimeoutLayer, read, write};
    /// # fn only_operators() -> impl AdsLayer { TimeoutLayer::new(std::time::Duration::MAX) }
    /// # async fn setpoint() -> Data<f32> { Data(180.0) }
    /// # async fn set_setpoint(Data(_): Data<f32>) {}
    /// # async fn start() {}
    /// # const OVEN: u32 = 0x1000;
    /// let operators = AdsDeviceRouter::new()
    ///     .route((OVEN, 4), write(set_setpoint))
    ///     .route((OVEN, 8), write(start))
    ///     .layer(only_operators());
    ///
    /// let app: AdsDeviceRouter = AdsDeviceRouter::new()
    ///     .route((OVEN, 4), read(setpoint))
    ///     .merge(operators);
    /// ```
    pub fn merge(mut self, group: AdsDeviceRouter<S>) -> Self {
        self.groups.push(group);
        self
    }

    /// Adds a layer around this router. See [`AdsLayer`].
    ///
    /// It also runs for routes that you add afterwards. If there are several layers, the last one sees a
    /// request first.
    ///
    /// On the router that you serve, it runs for every request, also if there is no route for it, and if
    /// a client asks for the name or the state of this device. On a router that you
    /// [`merge`](Self::merge), it only runs for the routes of that router.
    pub fn layer(mut self, layer: impl AdsLayer) -> Self {
        self.layers.push(layer);
        self
    }

    /// Sets the PLC that the values are for. It decides where the fields of a struct are.
    ///
    /// The default is [`AdsTypeTarget::X64_4026`].
    pub fn target(mut self, target: AdsTypeTarget) -> Self {
        self.target = Some(target);
        self
    }

    /// Provides the state for all handlers so far. They get a clone of it as
    /// [`State<S>`](super::State).
    ///
    /// Handlers for another state can follow.
    pub fn with_state<S2>(self, state: S) -> AdsDeviceRouter<S2>
    where
        S: Clone,
    {
        let routes = self.routes.into_iter();
        let groups = self.groups.into_iter();
        AdsDeviceRouter {
            routes: routes
                .map(|(address, route)| (address, route.with_state(&state)))
                .collect(),
            groups: groups
                .map(|group| group.with_state(state.clone()))
                .collect(),
            layers: self.layers,
            device_info: self.device_info,
            read_state: self.read_state.map(|a| a.with_state(state.clone())),
            write_control: self.write_control.map(|a| a.with_state(state)),
            target: self.target,
        }
    }
}

impl<S: Clone + Send + Sync + 'static> AdsDeviceRouter<S> {
    /// Calls `handler` if a client asks for the state of this device. It returns an `AdsState`, or
    /// `(AdsState, DeviceState)`.
    ///
    /// Without it, the answer is `AdsState::Run` and 0.
    pub fn read_state<H, M>(mut self, handler: H) -> Self
    where
        H: Handler<M, S, Output: IntoAdsState>,
    {
        self.read_state = Some(Action::new(
            handler,
            |output, _| {
                let (ads_state, device_state) = output.into_state()?;
                Ok(Response::State(ads_state, device_state))
            },
            |_| Ok(()),
        ));
        self
    }

    /// Calls `handler` if a client asks to change the state of this device, for example to stop it.
    /// An argument of the type `AdsState` or `(AdsState, DeviceState)` is the state that the client
    /// asks for.
    ///
    /// Without it, the client gets `AdsErrDeviceSrvNotSupp`.
    pub fn write_control<H, M>(mut self, handler: H) -> Self
    where
        H: Handler<M, S, Output: IntoWriteResult>,
    {
        self.write_control = Some(on_write(handler));
        self
    }
}

impl AdsDeviceRouter {
    /// Checks the router and makes it ready for requests.
    pub(super) fn finish(self) -> Result<App, SetupError> {
        let (name, version) = self.device_info.ok_or(SetupError::MissingDeviceInfo)?;
        if let Err(source) = AdsString::<16>::try_from(name.as_str()) {
            return Err(SetupError::InvalidDeviceName { name, source });
        }

        let mut types = AdsTypeSet::new(self.target.unwrap_or(AdsTypeTarget::X64_4026));
        let leaves = leaves(self.routes, self.groups, &mut types)?;
        let table = Arc::new(Table::new(leaves)?);
        let mut finish =
            |action: Option<Action<()>>| action.map(|action| action.finish(&mut types)).transpose();
        let device = Device {
            name,
            version,
            read_state: finish(self.read_state)?,
            write_control: finish(self.write_control)?,
        };

        Ok(App {
            endpoint: self.layers.wrap(dispatch(device, table.clone())),
            table,
            types: Arc::new(Types::new(types)),
        })
    }

    /// The handlers of a router that was merged into another one, with its layers around them.
    fn into_leaves(self, types: &mut AdsTypeSet) -> Result<Vec<Leaf>, SetupError> {
        let setting = match &self {
            Self {
                device_info: Some(_),
                ..
            } => Some("device_info"),
            Self {
                read_state: Some(_),
                ..
            } => Some("read_state"),
            Self {
                write_control: Some(_),
                ..
            } => Some("write_control"),
            Self {
                target: Some(_), ..
            } => Some("target"),
            _ => None,
        };
        if let Some(setting) = setting {
            return Err(SetupError::SettingInGroup(setting));
        }

        let leaves = leaves(self.routes, self.groups, types)?;
        wrap(leaves, self.layers)
    }
}

/// All handlers of a router, with the layers of its routes and groups.
fn leaves(
    routes: Vec<(Address, Route)>,
    groups: Vec<AdsDeviceRouter>,
    types: &mut AdsTypeSet,
) -> Result<Vec<Leaf>, SetupError> {
    let mut all = Vec::new();
    for (address, route) in routes {
        let mut leaves = Vec::new();
        for (operation, action) in route.actions {
            leaves.push(Leaf {
                address,
                operation,
                endpoint: action.finish(types)?,
                concurrent: route.concurrent,
            });
        }
        all.extend(wrap(leaves, route.layers)?);
    }
    for group in groups {
        all.extend(group.into_leaves(types)?);
    }
    Ok(all)
}

/// Puts layers around several handlers at once. So a layer that allows one request at a time allows one
/// for all of them, and not one for each.
fn wrap(mut leaves: Vec<Leaf>, layers: Layers) -> Result<Vec<Leaf>, SetupError> {
    if layers.is_empty() {
        return Ok(leaves);
    }
    let table = Table::new(leaves.iter().cloned())?;
    let endpoint = layers.wrap(Arc::new(move |request| table.call(request)));
    for leaf in &mut leaves {
        leaf.endpoint = endpoint.clone();
    }
    Ok(leaves)
}

impl<S> Default for AdsDeviceRouter<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> fmt::Debug for AdsDeviceRouter<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdsDeviceRouter")
            .field("device_info", &self.device_info)
            .field("routes", &self.routes)
            .field("groups", &self.groups)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}
