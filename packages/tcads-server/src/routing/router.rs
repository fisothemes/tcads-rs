use super::app::App;
use super::handler::{Action, Reply};
use super::route::on_write;
use super::table::Table;
use super::types::Types;
use super::{Address, Handler, IntoAdsState, IntoWriteResult, Route, SetupError};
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
    device_info: Option<(String, AdsDeviceVersion)>,
    read_state: Option<Action<S>>,
    write_control: Option<Action<S>>,
    target: AdsTypeTarget,
}

impl<S> AdsDeviceRouter<S> {
    /// Creates a router without routes.
    pub fn new() -> Self {
        Self {
            routes: Vec::new(),
            device_info: None,
            read_state: None,
            write_control: None,
            target: AdsTypeTarget::X64_4026,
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

    /// Sets the PLC that the values are for. It decides where the fields of a struct are.
    ///
    /// The default is [`AdsTypeTarget::X64_4026`].
    pub fn target(mut self, target: AdsTypeTarget) -> Self {
        self.target = target;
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
        AdsDeviceRouter {
            routes: routes
                .map(|(address, route)| (address, route.with_state(&state)))
                .collect(),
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
                Ok(Reply::State(ads_state, device_state))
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

        let mut types = AdsTypeSet::new(self.target);
        let mut table = Table::default();
        for (address, route) in self.routes {
            for (operation, action) in route.actions {
                let endpoint = action.finish(&mut types)?;
                table.insert(address, operation, endpoint, route.concurrent)?;
            }
        }
        let mut finish =
            |action: Option<Action<()>>| action.map(|action| action.finish(&mut types)).transpose();
        let read_state = finish(self.read_state)?;
        let write_control = finish(self.write_control)?;

        Ok(App {
            name,
            version,
            table,
            read_state,
            write_control,
            types: Arc::new(Types::new(types)),
        })
    }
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
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}
