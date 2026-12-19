//! Tokio-backed [`TimerPort`] implementation for `lattice:app@1.4.0`
//! (`docs/specs/app_sdk/04-timer.md`).

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lattice_wasm_runtime::{TimerError, TimerPort};

/// Host timer backed by `std::time::Instant` (monotonic),
/// `std::time::SystemTime` (wall), and `tokio::time::sleep` (async).
#[derive(Clone, Debug)]
pub struct TokioTimerPort {
    start: Instant,
}

impl Default for TokioTimerPort {
    fn default() -> Self {
        Self::new()
    }
}

impl TokioTimerPort {
    /// Creates a timer port anchored to the current monotonic instant.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl TimerPort for TokioTimerPort {
    fn now_monotonic_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn now_wall_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| {
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn sleep(
        &self,
        duration_ms: u64,
    ) -> Pin<Box<dyn Future<Output = Result<(), TimerError>> + Send + '_>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(duration_ms)).await;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use lattice_wasm_runtime::TimerPort;

    use super::TokioTimerPort;

    #[tokio::test]
    async fn tokio_timer_port_clocks_and_sleep() {
        let port = TokioTimerPort::new();
        let t1 = port.now_monotonic_ms();
        assert!(port.now_wall_ms() > 0);
        port.sleep(10).await.expect("sleep succeeds");
        let t2 = port.now_monotonic_ms();
        assert!(t2 >= t1);
    }
}
