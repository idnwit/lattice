//! 1.4.0 async timer capability exposed through `futures-rs` traits
//! (`docs/specs/app_sdk/04-timer.md`).

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::Stream;
use futures::future::{Either, select};

use crate::abi::v1_4::runner_v1_4::lattice::app::timer_host as wit_timer;
pub use crate::abi::v1_4::runner_v1_4::lattice::app::types::TimerError;

type SleepFuture = Pin<Box<dyn Future<Output = Result<(), TimerError>>>>;

/// Error returned by [`timeout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeoutError {
    /// The deadline elapsed before the inner future resolved.
    Elapsed,
    /// The host timer sleep failed with a typed [`TimerError`].
    Timer(TimerError),
}

impl fmt::Display for TimeoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elapsed => f.write_str("timeout elapsed"),
            Self::Timer(error) => write!(f, "timer error: {error:?}"),
        }
    }
}

impl std::error::Error for TimeoutError {}

/// One-shot future backed by `timer-host::sleep` (TIMER-4).
pub struct Delay {
    inner: SleepFuture,
}

impl Delay {
    /// Wraps a sleep future directly (used by [`sleep`] and unit tests).
    pub(crate) fn from_future(
        future: impl Future<Output = Result<(), TimerError>> + 'static,
    ) -> Self {
        Self {
            inner: Box::pin(future),
        }
    }
}

impl Future for Delay {
    type Output = Result<(), TimerError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.inner.as_mut().poll(cx)
    }
}

/// Repeating timer stream backed by `timer-host::sleep` and
/// `timer-host::now-monotonic-ms` with zero OS threads in WASM (TIMER-4).
pub struct Interval {
    period_ms: u64,
    next_deadline_ms: Option<u64>,
    pending: Option<Delay>,
    now_monotonic: Box<dyn FnMut() -> u64>,
    make_sleep: Box<dyn FnMut(u64) -> Delay>,
}

impl Interval {
    /// Creates an interval using custom clock and sleep callbacks (for unit
    /// tests).
    #[cfg(test)]
    pub(crate) fn with_hooks(
        period: Duration,
        now_monotonic: impl FnMut() -> u64 + 'static,
        make_sleep: impl FnMut(u64) -> Delay + 'static,
    ) -> Self {
        Self {
            period_ms: duration_to_ms(period),
            next_deadline_ms: None,
            pending: None,
            now_monotonic: Box::new(now_monotonic),
            make_sleep: Box::new(make_sleep),
        }
    }
}

impl Stream for Interval {
    type Item = Result<(), TimerError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(delay) = this.pending.as_mut() {
            return match Pin::new(delay).poll(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(result) => {
                    this.pending = None;
                    if let Some(deadline) = this.next_deadline_ms.as_mut() {
                        *deadline = deadline.saturating_add(this.period_ms);
                    }
                    Poll::Ready(Some(result))
                }
            };
        }
        let now = (this.now_monotonic)();
        let deadline = *this
            .next_deadline_ms
            .get_or_insert_with(|| now.saturating_add(this.period_ms));
        let wait_ms = deadline.saturating_sub(now);
        let mut delay = (this.make_sleep)(wait_ms);
        match Pin::new(&mut delay).poll(cx) {
            Poll::Pending => {
                this.pending = Some(delay);
                Poll::Pending
            }
            Poll::Ready(result) => {
                this.next_deadline_ms = Some(deadline.saturating_add(this.period_ms));
                Poll::Ready(Some(result))
            }
        }
    }
}

/// Returns a [`Delay`] resolving after at least `duration` on the host
/// monotonic clock.
pub fn sleep(duration: Duration) -> Delay {
    sleep_ms(duration_to_ms(duration))
}

fn sleep_ms(duration_ms: u64) -> Delay {
    Delay::from_future(wit_timer::sleep(duration_ms))
}

/// Returns an [`Interval`] yielding ticks spaced by `period` on the host
/// monotonic clock.
pub fn interval(period: Duration) -> Interval {
    Interval {
        period_ms: duration_to_ms(period),
        next_deadline_ms: None,
        pending: None,
        now_monotonic: Box::new(now_monotonic_ms),
        make_sleep: Box::new(sleep_ms),
    }
}

/// Races `fut` against `sleep(duration)` and drops the loser (TIMER-4).
///
/// # Errors
///
/// [`TimeoutError::Elapsed`] when the delay wins, or [`TimeoutError::Timer`]
/// when the host timer returns a typed error.
pub async fn timeout<F: Future>(duration: Duration, fut: F) -> Result<F::Output, TimeoutError> {
    timeout_with_delay(sleep(duration), fut).await
}

/// Races `fut` against an explicit [`Delay`].
pub(crate) async fn timeout_with_delay<F: Future>(
    delay: Delay,
    fut: F,
) -> Result<F::Output, TimeoutError> {
    let fut = Box::pin(fut);
    match select(fut, delay).await {
        Either::Left((output, _delay)) => Ok(output),
        Either::Right((Ok(()), _fut)) => Err(TimeoutError::Elapsed),
        Either::Right((Err(error), _fut)) => Err(TimeoutError::Timer(error)),
    }
}

/// Returns monotonic milliseconds since worker process start (TIMER-2).
pub fn now_monotonic_ms() -> u64 {
    wit_timer::now_monotonic_ms()
}

/// Returns host Unix epoch time in milliseconds (TIMER-3).
pub fn now_wall_ms() -> u64 {
    wit_timer::now_wall_ms()
}

fn duration_to_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::task::{RawWaker, RawWakerVTable, Waker};

    use futures::StreamExt;

    use super::*;

    #[expect(
        clippy::disallowed_types,
        reason = "single-threaded guest unit test fake shares clock and readiness state"
    )]
    type TestCell<T> = std::cell::Cell<T>;

    #[expect(
        clippy::disallowed_types,
        reason = "single-threaded guest unit test fake records requested sleep durations"
    )]
    type TestRefCell<T> = std::cell::RefCell<T>;

    fn noop_waker() -> Waker {
        fn clone(_: *const ()) -> RawWaker {
            RawWaker::new(std::ptr::null(), &VTABLE)
        }
        fn noop(_: *const ()) {}
        const VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        // SAFETY: the vtable functions are pure no-ops that never dereference
        // the null data pointer.
        #[allow(unsafe_code)]
        unsafe {
            Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE))
        }
    }

    fn poll_once<F: Future>(mut fut: Pin<&mut F>) -> Poll<F::Output> {
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);
        fut.as_mut().poll(&mut cx)
    }

    #[test]
    fn delay_resolves_once_when_ready() {
        let ready = Rc::new(TestCell::new(false));
        let ready_clone = Rc::clone(&ready);
        let mut delay = Delay::from_future(std::future::poll_fn(move |_| {
            if ready_clone.get() {
                Poll::Ready(Ok(()))
            } else {
                Poll::Pending
            }
        }));
        assert!(poll_once(Pin::new(&mut delay)).is_pending());
        ready.set(true);
        assert_eq!(poll_once(Pin::new(&mut delay)), Poll::Ready(Ok(())));
    }

    #[test]
    fn interval_tracks_deadlines_with_monotonic_clock() {
        let now = Rc::new(TestCell::new(1000_u64));
        let requested = Rc::new(TestRefCell::new(Vec::new()));
        let now_clone = Rc::clone(&now);
        let req_clone = Rc::clone(&requested);
        let mut ticker = Interval::with_hooks(
            Duration::from_millis(250),
            move || now_clone.get(),
            move |ms| {
                req_clone.borrow_mut().push(ms);
                Delay::from_future(async { Ok(()) })
            },
        );
        let first = poll_once(Pin::new(&mut ticker.next()));
        assert_eq!(first, Poll::Ready(Some(Ok(()))));
        // Simulate late wakeup at 1300ms (50ms past 1250ms deadline):
        // next deadline is 1500ms, so wait should be 200ms.
        now.set(1300);
        let second = poll_once(Pin::new(&mut ticker.next()));
        assert_eq!(second, Poll::Ready(Some(Ok(()))));
        assert_eq!(*requested.borrow(), vec![250, 200]);
    }

    #[test]
    fn timeout_returns_output_when_future_wins() {
        let delay = Delay::from_future(std::future::pending());
        let mut fut = Box::pin(timeout_with_delay(delay, async { 42_u32 }));
        assert_eq!(poll_once(fut.as_mut()), Poll::Ready(Ok(42)));
    }

    #[test]
    fn timeout_returns_elapsed_when_delay_wins() {
        let delay = Delay::from_future(async { Ok(()) });
        let mut fut = Box::pin(timeout_with_delay(delay, std::future::pending::<u32>()));
        assert_eq!(
            poll_once(fut.as_mut()),
            Poll::Ready(Err(TimeoutError::Elapsed))
        );
    }

    #[test]
    fn timeout_propagates_timer_error() {
        let delay = Delay::from_future(async { Err(TimerError::Denied) });
        let mut fut = Box::pin(timeout_with_delay(delay, std::future::pending::<u32>()));
        assert_eq!(
            poll_once(fut.as_mut()),
            Poll::Ready(Err(TimeoutError::Timer(TimerError::Denied)))
        );
    }

    #[test]
    fn v1_4_time_and_export_surface_are_wired() {
        let _sleep: fn(Duration) -> Delay = sleep;
        let _interval: fn(Duration) -> Interval = interval;
        let _now_mono: fn() -> u64 = now_monotonic_ms;
        let _now_wall: fn() -> u64 = now_wall_ms;
        fn _timeout_ref<F: Future>(
            duration: Duration,
            fut: F,
        ) -> impl Future<Output = Result<F::Output, TimeoutError>> {
            timeout(duration, fut)
        }
        let _ = _timeout_ref::<std::future::Pending<()>>;
        let _runner_type: Option<crate::async_runner_v1_4::RunnerExportV1_4<DummyRunner>> = None;
        let _viewer_type: Option<crate::viewer_v1_4::ViewerExportV1_4<DummyViewer>> = None;
    }

    #[derive(Default)]
    struct DummyRunner;
    impl crate::AsyncRunner for DummyRunner {
        type Error = &'static str;
        async fn init(&mut self, _params: &[u8]) -> Result<(), Self::Error> {
            Ok(())
        }
        async fn load(&mut self, _state: &[u8]) -> Result<(), Self::Error> {
            Ok(())
        }
        async fn intent(&mut self, _method: &str, _payload: &[u8]) -> Result<(), Self::Error> {
            Ok(())
        }
        async fn state(&self) -> lattice_sync_state::Node {
            lattice_sync_state::Node::string("")
        }
        async fn tick(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct DummyViewer;
    impl crate::Viewer for DummyViewer {
        type Error = &'static str;
        fn load(&mut self, _bytes: &[u8]) -> Result<(), Self::Error> {
            Ok(())
        }
        fn render(&self, _env: &crate::RenderEnv) -> lattice_view_tree::ViewTree {
            lattice_view_tree::ViewTree {
                vocabulary_version: 0,
                nodes: Vec::new(),
            }
        }
        fn handle(
            &self,
            _event: &lattice_input_events::InputEventRecord,
        ) -> Result<Vec<crate::Action>, Self::Error> {
            Ok(Vec::new())
        }
    }
}
