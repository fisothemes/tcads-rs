//! The channels that carry the samples of a subscription from the reader to you.
//!
//! A channel holds a limited number of samples, [`DEFAULT_LIMIT`] unless you change it. When it is
//! full, the oldest sample makes room for the new one. So a slow reader never holds up the
//! connection, and always ends up with the latest value. [`AdsNotification::missed`] says how many
//! samples were dropped.
//!
//! Waiting for room is not an option. All samples and answers of a connection come through one
//! reader, so one full channel would stop everything else on that connection.

use super::AdsNotification;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How many unread samples a subscription holds, unless you change it with `set_limit`.
pub const DEFAULT_LIMIT: usize = 10_000;

/// What the two ends of a channel share. `W` is what wakes the receiver.
struct Shared<W> {
    queue: Mutex<Queue>,
    receiver: W,
}

struct Queue {
    samples: VecDeque<AdsNotification>,
    limit: usize,
    sender_gone: bool,
    receiver_gone: bool,
    /// How many threads wait for a sample. Waking nobody still costs a system call, so the blocking
    /// sender checks this first.
    #[cfg(feature = "blocking")]
    waiting: usize,
}

impl Queue {
    /// Adds a sample, and drops the oldest ones if there are too many. Does nothing, and returns
    /// `false`, if the receiver is gone.
    fn push(&mut self, sample: AdsNotification) -> bool {
        if self.receiver_gone {
            return false;
        }
        self.samples.push_back(sample);
        while self.samples.len() > self.limit
            && let Some(dropped) = self.samples.pop_front()
            && let Some(oldest) = self.samples.front_mut()
        {
            oldest.missed += dropped.missed + 1;
        }
        true
    }
}

impl<W> Shared<W> {
    fn new(receiver: W) -> Self {
        Self {
            queue: Mutex::new(Queue {
                samples: VecDeque::new(),
                limit: DEFAULT_LIMIT,
                sender_gone: false,
                receiver_gone: false,
                #[cfg(feature = "blocking")]
                waiting: 0,
            }),
            receiver,
        }
    }

    /// Ignores poisoning. No code that can panic runs under the lock.
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_limit(&self, limit: usize) {
        self.lock().limit = limit.max(1);
    }

    fn drop_receiver(&self) {
        let mut queue = self.lock();
        queue.receiver_gone = true;
        queue.samples = VecDeque::new();
    }
}

#[cfg(feature = "blocking")]
pub mod blocking {
    //! The channel of the blocking client.

    use super::{AdsNotification, Shared};
    use std::fmt;
    use std::sync::mpsc::{RecvError, RecvTimeoutError, TryRecvError};
    use std::sync::{Arc, Condvar, PoisonError};
    use std::time::Duration;

    /// Creates a channel for the samples of one subscription.
    pub fn channel() -> (NotificationSender, NotificationReceiver) {
        let shared = Arc::new(Shared::new(Condvar::new()));
        (
            NotificationSender(Arc::clone(&shared)),
            NotificationReceiver(shared),
        )
    }

    /// Puts samples in the channel. The reader has one for each subscription.
    pub struct NotificationSender(Arc<Shared<Condvar>>);

    impl NotificationSender {
        /// Adds a sample. Never waits: when the channel is full, the oldest sample is dropped.
        ///
        /// Returns `false` if the receiver is gone.
        pub fn send(&self, sample: AdsNotification) -> bool {
            let mut queue = self.0.lock();
            let sent = queue.push(sample);
            let is_waiting = queue.waiting > 0;
            drop(queue);
            if is_waiting {
                self.0.receiver.notify_one();
            }
            sent
        }
    }

    impl Drop for NotificationSender {
        fn drop(&mut self) {
            self.0.lock().sender_gone = true;
            self.0.receiver.notify_all();
        }
    }

    /// Receives the samples of a subscription.
    ///
    /// Holds [`DEFAULT_LIMIT`](super::DEFAULT_LIMIT) unread samples, or as many as you
    /// [set](Self::set_limit). When it is full, the oldest one is dropped, and
    /// [`AdsNotification::missed`] tells you.
    pub struct NotificationReceiver(Arc<Shared<Condvar>>);

    impl NotificationReceiver {
        /// Changes how many unread samples are held, at least 1.
        ///
        /// Use a higher limit when you need every sample but sometimes read late. Use 1 when you
        /// only want the latest value.
        pub fn set_limit(&self, limit: usize) {
            self.0.set_limit(limit);
        }

        /// Blocks until a sample arrives.
        ///
        /// Returns [`Err`] once the subscription has ended and every sample was read.
        pub fn recv(&self) -> Result<AdsNotification, RecvError> {
            let mut queue = self.0.lock();
            queue.waiting += 1;
            let mut queue = self
                .0
                .receiver
                .wait_while(queue, |q| q.samples.is_empty() && !q.sender_gone)
                .unwrap_or_else(PoisonError::into_inner);
            queue.waiting -= 1;
            queue.samples.pop_front().ok_or(RecvError)
        }

        /// Blocks until a sample arrives or `timeout` elapses.
        pub fn recv_timeout(&self, timeout: Duration) -> Result<AdsNotification, RecvTimeoutError> {
            let mut queue = self.0.lock();
            queue.waiting += 1;
            let (mut queue, _) = self
                .0
                .receiver
                .wait_timeout_while(queue, timeout, |q| q.samples.is_empty() && !q.sender_gone)
                .unwrap_or_else(PoisonError::into_inner);
            queue.waiting -= 1;
            match queue.samples.pop_front() {
                Some(sample) => Ok(sample),
                None if queue.sender_gone => Err(RecvTimeoutError::Disconnected),
                None => Err(RecvTimeoutError::Timeout),
            }
        }

        /// Returns the next sample if there is one, without blocking.
        pub fn try_recv(&self) -> Result<AdsNotification, TryRecvError> {
            let mut queue = self.0.lock();
            match queue.samples.pop_front() {
                Some(sample) => Ok(sample),
                None if queue.sender_gone => Err(TryRecvError::Disconnected),
                None => Err(TryRecvError::Empty),
            }
        }

        /// Returns an iterator that blocks until the next sample, and ends with the subscription.
        pub fn iter(&self) -> impl Iterator<Item = AdsNotification> + '_ {
            std::iter::from_fn(|| self.recv().ok())
        }
    }

    impl Drop for NotificationReceiver {
        fn drop(&mut self) {
            self.0.drop_receiver();
        }
    }

    impl fmt::Debug for NotificationReceiver {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("NotificationReceiver")
                .finish_non_exhaustive()
        }
    }
}

#[cfg(feature = "tokio")]
pub mod tokio {
    //! The channel of the Tokio client.

    use super::{AdsNotification, Shared};
    use futures_core::Stream;
    use std::fmt;
    use std::future::poll_fn;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::task::{Context, Poll, Waker, ready};
    use tokio::sync::mpsc::error::TryRecvError;
    use tokio::task::coop::poll_proceed;

    /// Creates a channel for the samples of one subscription.
    pub fn channel() -> (NotificationSender, NotificationReceiver) {
        let shared = Arc::new(Shared::new(Task::default()));
        (
            NotificationSender(Arc::clone(&shared)),
            NotificationReceiver(shared),
        )
    }

    /// The task that waits for a sample, if there is one.
    #[derive(Default)]
    struct Task(Mutex<Option<Waker>>);

    impl Task {
        fn waits(&self, waker: &Waker) {
            let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            waiting.replace(waker.clone());
        }

        fn wake(&self) {
            let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let waker = waiting.take();
            drop(waiting);
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }

    /// Puts samples in the channel. The reader has one for each subscription.
    pub struct NotificationSender(Arc<Shared<Task>>);

    impl NotificationSender {
        /// Adds a sample. Never waits: when the channel is full, the oldest sample is dropped.
        ///
        /// Returns `false` if the receiver is gone.
        pub fn send(&self, sample: AdsNotification) -> bool {
            let sent = self.0.lock().push(sample);
            self.0.receiver.wake();
            sent
        }
    }

    impl Drop for NotificationSender {
        fn drop(&mut self) {
            self.0.lock().sender_gone = true;
            self.0.receiver.wake();
        }
    }

    /// Receives the samples of a subscription.
    ///
    /// Holds [`DEFAULT_LIMIT`](super::DEFAULT_LIMIT) unread samples, or as many as you
    /// [set](Self::set_limit). When it is full, the oldest one is dropped, and
    /// [`AdsNotification::missed`] tells you.
    pub struct NotificationReceiver(Arc<Shared<Task>>);

    impl NotificationReceiver {
        /// Changes how many unread samples are held, at least 1.
        ///
        /// Use a higher limit when you need every sample but sometimes read late. Use 1 when you
        /// only want the latest value.
        pub fn set_limit(&self, limit: usize) {
            self.0.set_limit(limit);
        }

        /// Waits until a sample arrives.
        ///
        /// Returns [`None`] once the subscription has ended and every sample was read.
        ///
        /// No sample is lost if you stop waiting, for example in [`tokio::select!`].
        pub async fn recv(&mut self) -> Option<AdsNotification> {
            poll_fn(|cx| self.poll_recv(cx)).await
        }

        /// Returns the next sample if there is one, without waiting.
        pub fn try_recv(&mut self) -> Result<AdsNotification, TryRecvError> {
            let mut queue = self.0.lock();
            match queue.samples.pop_front() {
                Some(sample) => Ok(sample),
                None if queue.sender_gone => Err(TryRecvError::Disconnected),
                None => Err(TryRecvError::Empty),
            }
        }

        /// The poll version of [`recv`](Self::recv).
        pub fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Option<AdsNotification>> {
            // Lets other tasks run now and then, even if there is always a sample.
            let budget = ready!(poll_proceed(cx));

            let mut queue = self.0.lock();
            let sample = queue.samples.pop_front();
            if sample.is_none() && !queue.sender_gone {
                // Under the lock, so no sample can arrive unnoticed in between.
                self.0.receiver.waits(cx.waker());
                return Poll::Pending;
            }
            budget.made_progress();
            Poll::Ready(sample)
        }
    }

    impl Stream for NotificationReceiver {
        type Item = AdsNotification;

        fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.get_mut().poll_recv(cx)
        }
    }

    impl Drop for NotificationReceiver {
        fn drop(&mut self) {
            self.0.drop_receiver();
        }
    }

    impl fmt::Debug for NotificationReceiver {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("NotificationReceiver")
                .finish_non_exhaustive()
        }
    }
}

#[cfg(test)]
fn sample(value: u8) -> AdsNotification {
    AdsNotification::new(tcads_core::WindowsFileTime::from_raw(0), vec![value])
}

#[cfg(all(test, feature = "blocking"))]
mod blocking_tests {
    use super::blocking::{NotificationReceiver, channel};
    use super::sample;
    use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
    use std::thread;
    use std::time::Duration;

    /// The value of each waiting sample, and how many were missed before it.
    fn waiting(rx: &NotificationReceiver) -> Vec<(u8, u64)> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .map(|sample| (sample.value[0], sample.missed))
            .collect()
    }

    #[test]
    fn samples_arrive_in_order() {
        let (tx, rx) = channel();
        (1..=3).for_each(|value| assert!(tx.send(sample(value))));
        assert_eq!(waiting(&rx), [(1, 0), (2, 0), (3, 0)]);
    }

    #[test]
    fn a_full_channel_drops_the_oldest_samples_and_counts_them() {
        let (tx, rx) = channel();
        rx.set_limit(2);
        (1..=5).for_each(|value| assert!(tx.send(sample(value))));
        assert_eq!(waiting(&rx), [(4, 3), (5, 0)]);

        // The count starts again after it was read.
        tx.send(sample(6));
        assert_eq!(waiting(&rx), [(6, 0)]);
    }

    #[test]
    fn a_lower_limit_applies_from_the_next_sample() {
        let (tx, rx) = channel();
        (1..=5).for_each(|value| assert!(tx.send(sample(value))));
        rx.set_limit(2);
        tx.send(sample(6));
        assert_eq!(waiting(&rx), [(5, 4), (6, 0)]);
    }

    #[test]
    fn the_limit_is_at_least_one() {
        let (tx, rx) = channel();
        rx.set_limit(0);
        tx.send(sample(1));
        tx.send(sample(2));
        assert_eq!(waiting(&rx), [(2, 1)]);
    }

    #[test]
    fn waiting_samples_can_be_read_after_the_subscription_ended() {
        let (tx, rx) = channel();
        tx.send(sample(1));
        assert!(matches!(rx.try_recv(), Ok(first) if first.value == [1]));
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));

        tx.send(sample(2));
        drop(tx);
        assert_eq!(rx.recv().unwrap().value, [2]);
        assert!(rx.recv().is_err());
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
        assert!(rx.iter().next().is_none());
    }

    #[test]
    fn recv_timeout_tells_a_timeout_from_the_end() {
        let (tx, rx) = channel();
        let timeout = Duration::from_millis(1);
        assert_eq!(rx.recv_timeout(timeout), Err(RecvTimeoutError::Timeout));
        drop(tx);
        assert_eq!(
            rx.recv_timeout(timeout),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn send_returns_false_once_the_receiver_is_gone() {
        let (tx, rx) = channel();
        drop(rx);
        assert!(!tx.send(sample(1)));
    }

    #[test]
    fn a_waiting_receiver_is_woken() {
        let (tx, rx) = channel();
        let reader = thread::spawn(move || rx.iter().map(|sample| sample.value[0]).collect());
        thread::sleep(Duration::from_millis(20));
        tx.send(sample(1));
        thread::sleep(Duration::from_millis(20));
        drop(tx);
        let values: Vec<u8> = reader.join().unwrap();
        assert_eq!(values, [1]);
    }
}

#[cfg(all(test, feature = "tokio"))]
mod tokio_tests {
    use super::sample;
    use super::tokio::channel;
    use tokio::sync::mpsc::error::TryRecvError;

    #[tokio::test]
    async fn a_full_channel_drops_the_oldest_samples_and_counts_them() {
        let (tx, mut rx) = channel();
        rx.set_limit(2);
        (1..=5).for_each(|value| assert!(tx.send(sample(value))));

        let first = rx.recv().await.unwrap();
        assert_eq!((first.value, first.missed), (vec![4], 3));
        let second = rx.recv().await.unwrap();
        assert_eq!((second.value, second.missed), (vec![5], 0));
    }

    #[tokio::test]
    async fn waiting_samples_can_be_read_after_the_subscription_ended() {
        let (tx, mut rx) = channel();
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));

        tx.send(sample(1));
        drop(tx);
        assert_eq!(rx.recv().await.unwrap().value, [1]);
        assert!(rx.recv().await.is_none());
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
    }

    #[tokio::test]
    async fn send_returns_false_once_the_receiver_is_gone() {
        let (tx, rx) = channel();
        drop(rx);
        assert!(!tx.send(sample(1)));
    }

    #[tokio::test]
    async fn a_waiting_receiver_is_woken() {
        let (tx, mut rx) = channel();
        let reader = tokio::spawn(async move {
            let first = rx.recv().await.map(|sample| sample.value);
            (first, rx.recv().await.is_none())
        });
        tokio::task::yield_now().await;
        tx.send(sample(1));
        tokio::task::yield_now().await;
        drop(tx);
        assert_eq!(reader.await.unwrap(), (Some(vec![1]), true));
    }
}
