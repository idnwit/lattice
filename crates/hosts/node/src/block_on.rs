use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

const POLL_NAP: Duration = Duration::from_millis(1);

/// Drives one future to completion without creating an async runtime.
///
/// This is deliberately tiny and local to the node host: transport progress is
/// made independently by the owner thread, while this helper re-polls tokio
/// synchronization futures on a bounded sleep cadence. Cancellation and caller
/// timeouts are policy owned by callers above this crate.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::noop().clone();
    let mut context = Context::from_waker(&waker);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        thread::sleep(POLL_NAP);
    }
}

/// Drives one future until ready or a caller-local timeout elapses.
///
/// The future is always polled once, so a zero timeout still completes an
/// already-ready operation. A timeout only drops the local future; it is not a
/// protocol cancellation signal.
pub(crate) fn block_on_deadline<F: Future>(future: F, timeout: Duration) -> Option<F::Output> {
    let mut future = pin!(future);
    let waker = Waker::noop().clone();
    let mut context = Context::from_waker(&waker);
    let start = Instant::now();
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return Some(output);
        }
        let elapsed = start.elapsed();
        if elapsed >= timeout {
            return None;
        }
        let remaining = timeout.saturating_sub(elapsed);
        thread::sleep(POLL_NAP.min(remaining));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future;

    #[test]
    fn ready_future_completes() {
        assert_eq!(block_on(future::ready(7)), 7, "case=ready");
    }

    #[test]
    fn deadline_ready_future_completes_and_pending_times_out() {
        assert_eq!(
            block_on_deadline(future::ready(8), Duration::ZERO),
            Some(8),
            "case=ready_zero_deadline"
        );
        let started = Instant::now();
        assert_eq!(
            block_on_deadline(future::pending::<u8>(), Duration::from_millis(5)),
            None,
            "case=pending_deadline"
        );
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "case=deadline_is_bounded"
        );
        assert_eq!(
            block_on_deadline(future::ready(9), Duration::MAX),
            Some(9),
            "case=huge_deadline_no_overflow"
        );
    }
}
