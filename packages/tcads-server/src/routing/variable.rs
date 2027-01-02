use super::{Data, Route, Samples, read};
use futures_core::Stream;
use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use tcads_core::AdsType;
use tcads_serde::{DeserializeOwned, Serialize};
use tokio::sync::watch::{Receiver, Sender};

/// A value that your program shares with its clients.
///
/// Clones of a variable share the value. Pass one of them to
/// [`route`](super::AdsDeviceRouter::route) instead of handlers, and clients can read the value, write
/// it and subscribe to it, always as a whole.
///
/// A client can write everything that is a valid `T`. To check what it writes, or to let clients only
/// read, use handlers. They can share the variable as their [`State`](super::State).
///
/// # Example
///
/// An oven that heats up to the setpoint. Clients can change the setpoint, but not the temperature.
///
/// ```no_run
/// use std::time::Duration;
/// use tcads_server::core::AdsDeviceVersion;
/// use tcads_server::devices::tokio::AdsDevice;
/// use tcads_server::routing::{AdsDeviceRouter, Data, State, Variable, poll, read, serve};
///
/// const OVEN: u32 = 0x1000;
///
/// #[tokio::main]
/// async fn main() -> Result<(), Box<dyn std::error::Error>> {
///     let oven = Oven {
///         temperature: Variable::new(20.0),
///         setpoint: Variable::new(180.0),
///     };
///     let app = AdsDeviceRouter::new()
///         .device_info("Oven", AdsDeviceVersion::new(1, 0, 0))
///         .route((OVEN, 0), read(temperature).subscribe(poll(temperature)))
///         .route((OVEN, 4), oven.setpoint.clone())
///         .with_state(oven.clone());
///     tokio::spawn(heat(oven));
///
///     let device = AdsDevice::bind(26777, Duration::from_secs(5)).await?;
///     serve(device, app).await?;
///     Ok(())
/// }
///
/// #[derive(Clone)]
/// struct Oven {
///     temperature: Variable<f32>,
///     setpoint: Variable<f32>,
/// }
///
/// async fn temperature(State(oven): State<Oven>) -> Data<f32> {
///     Data(oven.temperature.get())
/// }
///
/// async fn heat(oven: Oven) {
///     loop {
///         tokio::time::sleep(Duration::from_millis(100)).await;
///         let setpoint = oven.setpoint.get();
///         oven.temperature.update(|t| *t += (setpoint - *t) * 0.1);
///     }
/// }
/// ```
pub struct Variable<T>(Arc<Sender<T>>);

impl<T> Variable<T> {
    /// Creates a variable with its first value.
    pub fn new(value: T) -> Self {
        Self(Arc::new(Sender::new(value)))
    }

    /// Returns a clone of the value.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.0.borrow().clone()
    }

    /// Changes the value, and returns what `change` returns. Subscribers get the new value.
    ///
    /// Nobody else can read or write the value while `change` runs, so no change is lost. Keep it
    /// short, and do not use the same variable in it, because that waits forever.
    ///
    /// ```
    /// # use tcads_server::routing::Variable;
    /// let count = Variable::new(1);
    /// let before = count.update(|n| std::mem::replace(n, *n + 1));
    /// assert_eq!((before, count.get()), (1, 2));
    /// ```
    pub fn update<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let mut result = None;
        self.0.send_modify(|value| result = Some(change(value)));
        result.expect("`send_modify` calls its argument")
    }

    /// Returns the values that the variable gets from now on, also those that clients write.
    ///
    /// ```no_run
    /// # use tcads_server::routing::Variable;
    /// # async fn example(setpoint: Variable<f32>) {
    /// let mut changes = setpoint.changes();
    /// while let Some(new) = changes.next().await {
    ///     println!("The new setpoint is {new}");
    /// }
    /// # }
    /// ```
    pub fn changes(&self) -> Changes<T> {
        Changes(Some(Next::Ready(self.0.subscribe())))
    }

    /// The current value, and then each change.
    fn values(&self) -> Changes<T> {
        let mut values = self.0.subscribe();
        values.mark_changed();
        Changes(Some(Next::Ready(values)))
    }
}

impl<T, S> From<Variable<T>> for Route<S>
where
    T: AdsType + Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
    S: Clone + Send + Sync + 'static,
{
    fn from(variable: Variable<T>) -> Self {
        let (reader, writer) = (variable.clone(), variable.clone());
        read(async move || Data(reader.get()))
            .write(async move |Data(new): Data<T>| writer.update(|value| *value = new))
            .subscribe(async move || Samples::new(Values(variable.values())))
    }
}

/// The new values of a [`Variable`], from [`changes`](Variable::changes). It is a [`Stream`], and
/// [`next`](Self::next) works without an extra crate.
///
/// If the value changes again before you ask for the next one, you only get the newest. Writing the
/// same value again counts as a change.
///
/// It ends when the last clone of the variable is gone.
pub struct Changes<T>(Option<Next<T>>);

enum Next<T> {
    Ready(Receiver<T>),
    Waiting(Waiting<T>),
}

/// Gives the receiver back after a change, or nothing if the variable is gone.
type Waiting<T> = Pin<Box<dyn Future<Output = Option<Receiver<T>>> + Send>>;

impl<T: Clone + Send + Sync + 'static> Changes<T> {
    /// Waits for the next value. `None` if the variable is gone.
    ///
    /// If you drop the future before it is done, no value is lost.
    pub async fn next(&mut self) -> Option<T> {
        poll_fn(|cx| self.poll_change(cx)).await
    }

    fn poll_change(&mut self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut waiting: Waiting<T> = match self.0.take() {
            Some(Next::Ready(mut values)) => {
                Box::pin(async move { values.changed().await.ok().map(|()| values) })
            }
            Some(Next::Waiting(waiting)) => waiting,
            None => return Poll::Ready(None),
        };
        let Poll::Ready(values) = waiting.as_mut().poll(cx) else {
            self.0 = Some(Next::Waiting(waiting));
            return Poll::Pending;
        };
        Poll::Ready(values.map(|mut values| {
            let value = values.borrow_and_update().clone();
            self.0 = Some(Next::Ready(values));
            value
        }))
    }
}

impl<T: Clone + Send + Sync + 'static> Stream for Changes<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.poll_change(cx)
    }
}

/// The values of a variable for its subscribers.
struct Values<T>(Changes<T>);

impl<T: Clone + Send + Sync + 'static> Stream for Values<T> {
    type Item = Data<T>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Data<T>>> {
        Poll::Ready(ready!(self.0.poll_change(cx)).map(Data))
    }
}

impl<T> Clone for Variable<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Default> Default for Variable<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Variable<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Variable").field(&*self.0.borrow()).finish()
    }
}

impl<T> fmt::Debug for Changes<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Changes").finish_non_exhaustive()
    }
}
