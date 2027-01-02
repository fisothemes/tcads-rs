use super::handler::{AddTypes, Endpoint, catch_panic};
use super::{Handler, IntoAdsData, Request, Response};
use crate::tasks::Notifier;
use futures_core::Stream;
use std::fmt;
use std::future::{Future, poll_fn};
use std::marker::PhantomData;
use std::pin::{Pin, pin};
use std::task::Poll::{self, Pending, Ready};
use std::time::Duration;
use tcads_core::{AdsNotificationAttrib, AdsReturnCode, AdsTransMode};
use tokio::time::{Instant, sleep_until};

/// The shortest time between two samples, unless a stream decides when to send.
const SHORTEST_CYCLE: Duration = Duration::from_millis(1);

/// What a client can subscribe to. Pass it to [`Route::subscribe`](super::Route::subscribe).
///
/// - [`poll(handler)`](poll) calls a handler for reading in each cycle of the client.
/// - A handler that returns [`Samples`] is called once, and its stream has the values.
///
/// `M` only helps the compiler, so you never have to write it.
#[diagnostic::on_unimplemented(
    message = "a client cannot subscribe to `{Self}` with the state `{S}`",
    note = "use `poll(handler)` for a handler that returns a value, or a handler that returns `Samples`"
)]
pub trait Subscribe<M, S>: Clone + Send + Sync + 'static {
    /// Calls the handler for a new subscription.
    #[doc(hidden)]
    fn open(
        self,
        request: Request,
        state: S,
    ) -> impl Future<Output = Result<Feed, AdsReturnCode>> + Send;

    /// Adds the PLC types that the handler uses.
    #[doc(hidden)]
    fn add_types() -> [AddTypes; 2];

    /// Puts the layers of the handler around it.
    #[doc(hidden)]
    fn wrap(&self, endpoint: Endpoint) -> Endpoint;
}

/// See [`poll`].
#[derive(Debug, Clone, Copy)]
pub struct PollHandler<H>(H);

/// Lets clients subscribe to a handler for reading. It is called in each cycle of the client, and the
/// client gets what it returns.
///
/// It is called once before the client gets an answer. If this fails, the client cannot subscribe and
/// gets the error. Later, a call that fails is skipped.
///
/// A client chooses between two modes. It gets the value in each cycle, or only if the value is
/// different from the last one that it got. The shortest cycle is 1 ms.
///
/// # Example
///
/// ```
/// # use tcads_server::routing::{AdsDeviceRouter, Data};
/// use tcads_server::routing::{poll, read};
///
/// # async fn temperature() -> Data<f32> { Data(21.5) }
/// # const OVEN: u32 = 0x1000;
/// # let app: AdsDeviceRouter = AdsDeviceRouter::new()
/// .route((OVEN, 0), read(temperature).subscribe(poll(temperature)))
/// # ;
/// ```
pub fn poll<H>(handler: H) -> PollHandler<H> {
    PollHandler(handler)
}

/// The values of a subscription, as a stream. Return it from a handler that you pass to
/// [`Route::subscribe`](super::Route::subscribe).
///
/// The items are [`Data`](super::Data) or [`RawData`](super::RawData), or a `Result` with one of them.
/// An error is skipped, and so is an item that is longer than the client asked for.
///
/// The stream is dropped if the client unsubscribes or is gone. If the stream ends, the client gets a
/// sample without data, which says that the subscription ended.
///
/// # Example
///
/// Sends the temperature when it changes. `WatchStream` is from the crate `tokio-stream`.
///
/// ```
/// use tcads_server::routing::{Data, Samples, State};
/// use tokio::sync::watch;
/// use tokio_stream::{Stream, StreamExt, wrappers::WatchStream};
///
/// #[derive(Clone)]
/// struct Oven {
///     temperature: watch::Receiver<f32>,
/// }
///
/// async fn watch_temperature(
///     State(oven): State<Oven>,
/// ) -> Samples<impl Stream<Item = Data<f32>>> {
///     Samples::new(WatchStream::new(oven.temperature).map(Data))
/// }
/// ```
#[derive(Debug, Clone)]
#[must_use = "samples are only sent if the handler returns them"]
pub struct Samples<St> {
    stream: St,
    every: bool,
}

impl<St> Samples<St> {
    /// Sends the newest value of each cycle, as a PLC does. **Values in between are skipped.**
    ///
    /// The client chooses the cycle, and whether it gets the value in each cycle or only if it is
    /// different from the last one that it got.
    pub fn new(stream: St) -> Self {
        let every = false;
        Self { stream, every }
    }

    /// Sends each item at once, for example for alarms. The cycle and the mode that the client asks for
    /// are ignored.
    pub fn every(stream: St) -> Self {
        let every = true;
        Self { stream, every }
    }
}

/// What a handler returns that opens a subscription: [`Samples`], or a `Result` with them.
#[diagnostic::on_unimplemented(
    message = "a handler that opens a subscription cannot return `{Self}`",
    note = "return `Samples`, or wrap a handler that returns a value in `poll(..)`"
)]
pub trait IntoSamples {
    /// The stream with the values.
    type Stream: Stream<Item: IntoAdsData> + Send + 'static;

    /// Turns it into samples, or into an error that refuses the subscription.
    fn into_samples(self) -> Result<Samples<Self::Stream>, AdsReturnCode>;
}

impl<St: Stream<Item: IntoAdsData> + Send + 'static> IntoSamples for Samples<St> {
    type Stream = St;

    fn into_samples(self) -> Result<Samples<St>, AdsReturnCode> {
        Ok(self)
    }
}

impl<T: IntoSamples, E: Into<AdsReturnCode>> IntoSamples for Result<T, E> {
    type Stream = T::Stream;

    fn into_samples(self) -> Result<Samples<T::Stream>, AdsReturnCode> {
        self.map_err(Into::into)?.into_samples()
    }
}

/// Keeps the two implementations of [`Subscribe`] apart.
pub struct Polled<M>(PhantomData<M>);
pub struct Streamed<M>(PhantomData<M>);

impl<H, M, S> Subscribe<Polled<M>, S> for PollHandler<H>
where
    H: Handler<M, S, Output: IntoAdsData>,
    S: Clone + Send + Sync + 'static,
{
    async fn open(self, request: Request, state: S) -> Result<Feed, AdsReturnCode> {
        let plan = Plan::of(&request)?;
        let first = self.read(&request, &state).await?;
        if first.len() > plan.length {
            return Err(AdsReturnCode::AdsErrDeviceInvalidSize);
        }

        Ok(Feed::new(async move |sink: Sink| {
            let mut timer = Timer::new(plan.cycle);
            let mut last = first;
            let mut open = sink.send(&last);
            while open {
                timer.next().await;
                let read = async { self.read(&request, &state).await.map(Response::Data) };
                if let Ok(Response::Data(data)) = catch_panic(read).await
                    && (plan.cyclic || data != last)
                {
                    open = sink.send(&data);
                    last = data;
                }
            }
        }))
    }

    fn add_types() -> [AddTypes; 2] {
        [H::add_types, H::Output::add_types]
    }

    fn wrap(&self, endpoint: Endpoint) -> Endpoint {
        self.0.wrap(endpoint)
    }
}

impl<H> PollHandler<H> {
    async fn read<M, S>(&self, request: &Request, state: &S) -> Result<Vec<u8>, AdsReturnCode>
    where
        H: Handler<M, S, Output: IntoAdsData>,
        S: Sync,
    {
        let output = self.0.clone().call(request, state).await?;
        output.into_data(request)
    }
}

impl<H, M, S> Subscribe<Streamed<M>, S> for H
where
    H: Handler<M, S, Output: IntoSamples>,
    S: Clone + Send + Sync + 'static,
{
    async fn open(self, request: Request, state: S) -> Result<Feed, AdsReturnCode> {
        let plan = Plan::of(&request)?;
        let Samples { stream, every } = self.call(&request, &state).await?.into_samples()?;
        if Item::<H::Output>::length(&request).is_some_and(|length| length > plan.length) {
            return Err(AdsReturnCode::AdsErrDeviceInvalidSize);
        }

        Ok(match every {
            true => Feed::new(async move |sink| send_every(stream, &request, sink).await),
            false => Feed::new(async move |sink| send_newest(stream, &request, plan, sink).await),
        })
    }

    fn add_types() -> [AddTypes; 2] {
        [H::add_types, Item::<H::Output>::add_types]
    }

    fn wrap(&self, endpoint: Endpoint) -> Endpoint {
        Handler::wrap(self, endpoint)
    }
}

type Item<T> = <<T as IntoSamples>::Stream as Stream>::Item;

/// How a client wants its samples.
#[derive(Clone, Copy)]
struct Plan {
    /// In each cycle, or only if the value changed.
    cyclic: bool,
    cycle: Duration,
    length: usize,
}

impl Plan {
    fn of(request: &Request) -> Result<Self, AdsReturnCode> {
        let attributes = request.attributes();
        let attributes = attributes.ok_or(AdsReturnCode::AdsErrDeviceError)?;
        Ok(Self {
            cyclic: is_cyclic(attributes)?,
            cycle: attributes.cycle_time().max(SHORTEST_CYCLE),
            length: attributes.length() as usize,
        })
    }
}

/// Whether the client wants a value in each cycle. A PLC accepts other modes too, but never sends
/// anything for them, which is hard to notice. So they are an error here.
fn is_cyclic(attributes: &AdsNotificationAttrib) -> Result<bool, AdsReturnCode> {
    match attributes.trans_mode() {
        AdsTransMode::ServerCycle => Ok(true),
        AdsTransMode::ServerOnChange => Ok(false),
        _ => Err(AdsReturnCode::AdsErrDeviceInvalidParm),
    }
}

async fn send_every<St: Stream<Item: IntoAdsData>>(stream: St, request: &Request, sink: Sink) {
    let mut stream = pin!(stream);
    let mut next = async || {
        poll_fn(|cx| {
            let item = stream.as_mut().poll_next(cx);
            item.map(|item| item.map(|item| item.into_data(request)))
        })
        .await
    };
    while let Some(data) = next().await {
        if let Ok(data) = data
            && !sink.send(&data)
        {
            return;
        }
        // A stream that always has an item would not let other tasks run.
        tokio::task::coop::consume_budget().await;
    }
}

async fn send_newest<St: Stream<Item: IntoAdsData>>(
    stream: St,
    request: &Request,
    plan: Plan,
    sink: Sink,
) {
    let mut stream = pin!(stream);
    let mut timer = Timer::new(Duration::ZERO);
    // The newest value, and whether it arrived after the last sample.
    let mut newest: Option<Vec<u8>> = None;
    let mut is_new = false;
    let mut last: Option<Vec<u8>> = None;

    loop {
        let ended = poll_fn(|cx| {
            // Takes what is there, but not without end.
            for _ in 0..64 {
                match stream.as_mut().poll_next(cx) {
                    Ready(Some(item)) => {
                        if let Ok(data) = item.into_data(request) {
                            (newest, is_new) = (Some(data), true);
                        }
                    }
                    Ready(None) => return Ready(true),
                    Pending if newest.is_some() && (is_new || plan.cyclic) => {
                        return timer.poll(cx).map(|()| false);
                    }
                    Pending => return Pending,
                }
            }
            cx.waker().wake_by_ref();
            match newest.is_some() {
                true => timer.poll(cx).map(|()| false),
                false => Pending,
            }
        })
        .await;

        let send = match plan.cyclic {
            true => is_new || !ended,
            false => is_new && newest != last,
        };
        if let Some(data) = newest.as_ref().filter(|_| send) {
            if !sink.send(data) {
                return;
            }
            last.clone_from(&newest);
            timer.restart(plan.cycle);
        }
        is_new = false;
        if ended {
            return;
        }
    }
}

/// Ends once per cycle. If a cycle took too long, the next one starts late, and none is made up for.
struct Timer {
    next: Instant,
    cycle: Duration,
    sleep: Pin<Box<tokio::time::Sleep>>,
}

impl Timer {
    fn new(cycle: Duration) -> Self {
        let next = Instant::now() + cycle;
        Self {
            next,
            cycle,
            sleep: Box::pin(sleep_until(next)),
        }
    }

    async fn next(&mut self) {
        poll_fn(|cx| self.poll(cx)).await;
        self.restart(self.cycle);
    }

    fn poll(&mut self, cx: &mut std::task::Context<'_>) -> Poll<()> {
        self.sleep.as_mut().poll(cx)
    }

    /// Starts the next cycle where the last one ended.
    fn restart(&mut self, cycle: Duration) {
        let now = Instant::now();
        self.next += cycle;
        if self.next <= now {
            self.next = now + cycle;
        }
        self.sleep.as_mut().reset(self.next);
    }
}

/// An open subscription, as a layer sees it. It sends the samples once the client has its answer.
pub struct Feed(Box<dyn FnOnce(Sink) -> Running + Send>);

type Running = Pin<Box<dyn Future<Output = ()> + Send>>;

impl fmt::Debug for Feed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Feed").finish_non_exhaustive()
    }
}

impl Feed {
    fn new<F, Fut>(run: F) -> Self
    where
        F: FnOnce(Sink) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        Self(Box::new(move |sink| Box::pin(run(sink))))
    }

    /// Runs until the stream ends, or the subscription does.
    pub(super) fn run(self, notifier: Notifier, length: u32) -> impl Future<Output = ()> + Send {
        let length = length as usize;
        (self.0)(Sink { notifier, length })
    }
}

/// Where the samples go.
pub struct Sink {
    notifier: Notifier,
    length: usize,
}

impl Sink {
    /// Sends a sample, unless the client cannot use it. Returns whether the subscription is still open.
    fn send(&self, data: &[u8]) -> bool {
        // An empty sample means that the subscription ended.
        let fits = !data.is_empty() && data.len() <= self.length;
        !fits || self.notifier.notify(data).is_ok()
    }
}
