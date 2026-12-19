//! Shared `timer-host` gating, active-sleep drop guard, and host trait
//! implementation for `lattice:app@1.4.0` (`docs/specs/app_sdk/04-timer.md`).

use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use lattice_wasm_runtime::{TimerError, TimerPort};
use wasmtime::component::{Accessor, HasSelf};

use crate::async_store::AsyncHostState;
use crate::bindings::runner_bindings_v1_4::lattice::app::timer_host as wit_timer;
use crate::bindings::runner_bindings_v1_4::lattice::app::types as wit_v1_4;

type AccessorStateV1_4<'a, T> = &'a Accessor<T, HasSelf<AsyncHostState>>;

/// Drop guard that signals slot release when the owning sleep future resolves
/// or is cancelled by timeout, drop, or trap (TIMER-11).
pub(crate) struct ActiveSleepGuard {
    done: SyncSender<()>,
}

impl ActiveSleepGuard {
    pub(crate) fn new(done: SyncSender<()>) -> Self {
        Self { done }
    }
}

impl Drop for ActiveSleepGuard {
    fn drop(&mut self) {
        if self.done.try_send(()).is_err() {
            // The owning store already dropped or the bounded slot queue is full.
        }
    }
}

fn wit_timer_error(error: TimerError) -> wit_v1_4::TimerError {
    match error {
        TimerError::Denied => wit_v1_4::TimerError::Denied,
        TimerError::InvalidDuration => wit_v1_4::TimerError::InvalidDuration,
        TimerError::LimitReached => wit_v1_4::TimerError::LimitReached,
    }
}

/// Checks stage and grant for one clock read (`now-monotonic-ms` /
/// `now-wall-ms`). Returns `0` when denied or unavailable (TIMER-9, TIMER-10).
pub(crate) fn read_clock(state: &AsyncHostState, wall: bool) -> u64 {
    let (Some(port), Some(grant)) = (state.timer_host.as_ref(), state.timer_grant.as_ref()) else {
        return 0;
    };
    if grant.check_clock(state.export_stage()).is_err() {
        return 0;
    }
    if wall {
        port.now_wall_ms()
    } else {
        port.now_monotonic_ms()
    }
}

/// Authorizes and starts one bounded async sleep, returning the host port and
/// an [`ActiveSleepGuard`] that releases the slot on completion or drop.
pub(crate) fn begin_sleep(
    state: &mut AsyncHostState,
    duration_ms: u64,
) -> Result<(Arc<dyn TimerPort>, ActiveSleepGuard), TimerError> {
    state.drain_finished_sleeps();
    let stage = state.export_stage();
    let Some(port) = state.timer_host.as_ref().map(Arc::clone) else {
        return Err(TimerError::Denied);
    };
    let Some(grant) = state.timer_grant.as_mut() else {
        return Err(TimerError::Denied);
    };
    grant.begin_sleep(stage, duration_ms)?;
    Ok((port, ActiveSleepGuard::new(state.sleep_done_tx.clone())))
}

impl<T> wit_timer::HostWithStore<T> for HasSelf<AsyncHostState> {
    async fn sleep(
        accessor: AccessorStateV1_4<'_, T>,
        duration_ms: u64,
    ) -> Result<(), wit_v1_4::TimerError> {
        let (port, _sleep_guard) = accessor
            .with(|mut access| begin_sleep(access.get(), duration_ms))
            .map_err(wit_timer_error)?;
        port.sleep(duration_ms).await.map_err(wit_timer_error)
    }
}

impl wit_timer::Host for AsyncHostState {
    fn now_monotonic_ms(&mut self) -> u64 {
        read_clock(self, false)
    }

    fn now_wall_ms(&mut self) -> u64 {
        read_clock(self, true)
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::mpsc::sync_channel;
    use std::time::Instant;

    use lattice_wasm_runtime::{RunnerExport, TimerError, TimerGrant, TimerPolicy, TimerPort};
    use wasmtime::component::ResourceTable;

    use crate::async_runner::AsyncRunnerGrants;
    use crate::async_store::AsyncHostState;
    use crate::store::{CallKind, InstanceResourceLimits};

    use super::{begin_sleep, read_clock};

    struct FakeTimerPort {
        start: Instant,
        wall: u64,
    }

    impl FakeTimerPort {
        fn new() -> Self {
            Self {
                start: Instant::now(),
                wall: 1_700_000_000_000,
            }
        }
    }

    impl TimerPort for FakeTimerPort {
        fn now_monotonic_ms(&self) -> u64 {
            10 + u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX - 10)
        }

        fn now_wall_ms(&self) -> u64 {
            self.wall
        }

        fn sleep(
            &self,
            _duration_ms: u64,
        ) -> Pin<Box<dyn Future<Output = Result<(), TimerError>> + Send + '_>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn state(
        call_kind: CallKind,
        port: Option<Arc<dyn TimerPort>>,
        grant: Option<TimerGrant>,
    ) -> AsyncHostState {
        let cap = grant
            .as_ref()
            .map_or(1, |g| {
                usize::try_from(g.policy().max_active()).unwrap_or(16)
            })
            .max(1);
        let (sleep_done_tx, sleep_done_rx) = sync_channel(cap);
        AsyncHostState {
            limits: InstanceResourceLimits::v1_3(1024 * 1024),
            process_host: None,
            fs_host: None,
            net_host: None,
            timer_host: port,
            timer_grant: grant,
            sleep_done_tx,
            sleep_done_rx,
            table: ResourceTable::new(),
            call_kind,
            process_tx: None,
        }
    }

    #[test]
    fn ungranted_timer_fails_closed() {
        let mut host = state(CallKind::Runner(RunnerExport::Intent), None, None);
        assert_eq!(read_clock(&host, false), 0);
        assert_eq!(read_clock(&host, true), 0);
        assert!(matches!(
            begin_sleep(&mut host, 100),
            Err(TimerError::Denied)
        ));
    }

    #[test]
    fn granted_timer_clocks_and_stage_gating() {
        let port = Arc::new(FakeTimerPort::new());
        let grant = TimerGrant::new(TimerPolicy::default());
        let mut host = state(
            CallKind::Runner(RunnerExport::Intent),
            Some(port),
            Some(grant),
        );
        let t1 = read_clock(&host, false);
        let t2 = read_clock(&host, false);
        assert!(t2 >= t1);
        assert!(read_clock(&host, true) > 0);

        host.call_kind = CallKind::Runner(RunnerExport::Query);
        assert!(read_clock(&host, false) > 0);
        assert!(matches!(
            begin_sleep(&mut host, 100),
            Err(TimerError::Denied)
        ));

        host.call_kind = CallKind::Runner(RunnerExport::State);
        assert_eq!(read_clock(&host, false), 0);
        assert_eq!(read_clock(&host, true), 0);
        assert!(matches!(
            begin_sleep(&mut host, 100),
            Err(TimerError::Denied)
        ));

        host.call_kind = CallKind::Runner(RunnerExport::Tick);
        assert!(read_clock(&host, false) > 0);
        let (_p, guard) = begin_sleep(&mut host, 100).expect("sleep allowed in tick");
        assert_eq!(host.timer_grant.as_ref().unwrap().active_sleeps(), 1);
        drop(guard);
        host.drain_finished_sleeps();
        assert_eq!(host.timer_grant.as_ref().unwrap().active_sleeps(), 0);
    }

    #[test]
    fn timer_bounds_and_drop_guard_release_slots() {
        let port = Arc::new(FakeTimerPort::new());
        let policy = TimerPolicy::try_new(200, 1).expect("policy");
        let grant = TimerGrant::new(policy);
        let mut host = state(
            CallKind::Runner(RunnerExport::Tick),
            Some(port),
            Some(grant),
        );

        assert!(matches!(
            begin_sleep(&mut host, 199),
            Err(TimerError::InvalidDuration)
        ));
        let (_p, first) = begin_sleep(&mut host, 200).expect("first sleep");
        assert!(matches!(
            begin_sleep(&mut host, 200),
            Err(TimerError::LimitReached)
        ));
        drop(first);
        let (_p2, second) = begin_sleep(&mut host, 200).expect("slot released");
        drop(second);

        host.timer_grant.as_mut().unwrap().revoke();
        assert_eq!(read_clock(&host, false), 0);
        assert!(matches!(
            begin_sleep(&mut host, 200),
            Err(TimerError::Denied)
        ));
    }

    #[test]
    fn grants_from_manifest_v1_4_gates_timer() {
        let v1_3 = AsyncRunnerGrants::from_manifest_v1_4(1, 3, 0, 0, 0, true, true);
        assert!(!v1_3.allows_timer());
        let v1_4_no_timer = AsyncRunnerGrants::from_manifest_v1_4(1, 4, 0, 0, 0, false, true);
        assert!(!v1_4_no_timer.allows_timer());
        let v1_4_timer = AsyncRunnerGrants::from_manifest_v1_4(1, 4, 0, 0, 0, true, true);
        assert!(v1_4_timer.allows_timer());
        assert!(AsyncRunnerGrants::timer().allows_timer());
        assert!(AsyncRunnerGrants::none().with_timer().allows_timer());
    }

    #[tokio::test]
    async fn unavailable_timer_port_fails_closed() {
        let port = crate::UnavailableTimerPort;
        assert_eq!(port.now_monotonic_ms(), 0);
        assert_eq!(port.now_wall_ms(), 0);
        assert!(matches!(port.sleep(100).await, Err(TimerError::Denied)));
    }

    #[test]
    fn compile_viewer_v1_4_rejects_malformed_bytes() {
        let engine = crate::AsyncWasmEngine::new(crate::EngineLimits::default()).expect("engine");
        let err = engine
            .compile_viewer_v1_4(b"not-wasm", crate::ViewerGrants::none())
            .expect_err("malformed bytes");
        assert!(matches!(err, crate::WasmEngineError::MalformedComponent));
    }
}
