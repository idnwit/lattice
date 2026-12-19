//! Typed `timer` capability policy, stage rules, and host port trait for
//! `lattice:app@1.4.0` (`docs/specs/app_sdk/04-timer.md`,
//! `docs/specs/app_sdk/15-wasm-runtime-async.md`).

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bounds::{TIMER_DEFAULT_MAX_ACTIVE, TIMER_MIN_INTERVAL_FLOOR_MS};
use crate::error::WasmRuntimeError;
use crate::runner_order::RunnerExport;

/// Active runner invocation stage for capability gating (WR-76).
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExportStage {
    /// No export is currently running.
    #[default]
    Idle,
    /// Inside `init`.
    Init,
    /// Inside `load`.
    Load,
    /// Inside `intent`.
    Intent,
    /// Inside `tick` (WR-98).
    Tick,
    /// Inside `state`.
    State,
    /// Inside `state-delta`.
    StateDelta,
    /// Inside `process-event`.
    ProcessEvent,
    /// Inside `query`.
    Query,
}

impl ExportStage {
    /// Maps an optional active [`RunnerExport`] to its [`ExportStage`].
    pub const fn from_runner_export(export: Option<RunnerExport>) -> Self {
        match export {
            None => Self::Idle,
            Some(RunnerExport::Init) => Self::Init,
            Some(RunnerExport::Load) => Self::Load,
            Some(RunnerExport::Intent) => Self::Intent,
            Some(RunnerExport::Tick) => Self::Tick,
            Some(RunnerExport::State) => Self::State,
            Some(RunnerExport::StateDelta) => Self::StateDelta,
            Some(RunnerExport::ProcessEvent) => Self::ProcessEvent,
            Some(RunnerExport::Query) => Self::Query,
        }
    }

    /// Whether `fs` reads are permitted in this stage.
    pub const fn allows_fs_read(self) -> bool {
        matches!(
            self,
            Self::Init | Self::Load | Self::Intent | Self::Tick | Self::ProcessEvent | Self::Query
        )
    }

    /// Whether `fs` writes are permitted in this stage.
    pub const fn allows_fs_write(self) -> bool {
        matches!(
            self,
            Self::Init | Self::Load | Self::Intent | Self::Tick | Self::ProcessEvent
        )
    }

    /// Whether `net` operations are permitted in this stage.
    pub const fn allows_net(self) -> bool {
        matches!(
            self,
            Self::Init | Self::Load | Self::Intent | Self::Tick | Self::ProcessEvent
        )
    }

    /// Whether `timer-host::sleep` is permitted in this stage (TIMER-8).
    pub const fn allows_timer_sleep(self) -> bool {
        matches!(
            self,
            Self::Init | Self::Load | Self::Intent | Self::Tick | Self::ProcessEvent
        )
    }

    /// Whether `timer-host::now-monotonic-ms` and `now-wall-ms` are permitted
    /// in this stage (TIMER-9, TIMER-10).
    pub const fn allows_timer_clock(self) -> bool {
        matches!(
            self,
            Self::Init | Self::Load | Self::Intent | Self::Tick | Self::ProcessEvent | Self::Query
        )
    }

    /// Whether `process-host` calls are permitted in this stage.
    pub const fn allows_process_host(self) -> bool {
        matches!(
            self,
            Self::Init | Self::Load | Self::Intent | Self::Tick | Self::ProcessEvent | Self::Query
        )
    }
}

/// Typed `timer-host` error in exact WIT declaration order (WA-51).
#[derive(
    Clone, Copy, Debug, Error, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum TimerError {
    /// Missing `timer` capability grant, disallowed stage, or revoked
    /// authority.
    #[error("denied")]
    Denied,
    /// Requested duration violates `min_interval_ms` or the minimum floor.
    #[error("invalid-duration")]
    InvalidDuration,
    /// Active concurrent sleeps for the instance reached `max_active`.
    #[error("limit-reached")]
    LimitReached,
}

impl TimerError {
    /// Exact WIT kebab-case spelling of this error variant.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::InvalidDuration => "invalid-duration",
            Self::LimitReached => "limit-reached",
        }
    }
}

/// Resolved manifest policy bounds for one `timer` capability declaration
/// (MF-62, MF-63, MF-72).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerPolicy {
    min_interval_ms: u64,
    max_active: u32,
}

impl Default for TimerPolicy {
    fn default() -> Self {
        Self {
            min_interval_ms: TIMER_MIN_INTERVAL_FLOOR_MS,
            max_active: TIMER_DEFAULT_MAX_ACTIVE,
        }
    }
}

impl TimerPolicy {
    /// Validates and constructs one resolved timer policy.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidCapabilityResource`] when `min_interval_ms`
    /// is below [`TIMER_MIN_INTERVAL_FLOOR_MS`] or `max_active` is `0`.
    pub const fn try_new(min_interval_ms: u64, max_active: u32) -> Result<Self, WasmRuntimeError> {
        if min_interval_ms < TIMER_MIN_INTERVAL_FLOOR_MS || max_active == 0 {
            return Err(WasmRuntimeError::InvalidCapabilityResource);
        }
        Ok(Self {
            min_interval_ms,
            max_active,
        })
    }

    /// Minimum permitted sleep duration in milliseconds.
    pub const fn min_interval_ms(self) -> u64 {
        self.min_interval_ms
    }

    /// Maximum permitted concurrent sleeps for one instance.
    pub const fn max_active(self) -> u32 {
        self.max_active
    }
}

impl fmt::Display for TimerPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "min_interval_ms={}, max_active={}",
            self.min_interval_ms, self.max_active
        )
    }
}

/// Sans-IO permission and active-sleep tracker for one runner instance's
/// `timer` capability (TIMER-1, TIMER-5, TIMER-6, TIMER-8 through TIMER-11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimerGrant {
    policy: TimerPolicy,
    active_sleeps: u32,
    revoked: bool,
}

impl TimerGrant {
    /// Creates an active grant enforcing `policy`.
    pub const fn new(policy: TimerPolicy) -> Self {
        Self {
            policy,
            active_sleeps: 0,
            revoked: false,
        }
    }

    /// The resolved timer policy bounds.
    pub const fn policy(&self) -> TimerPolicy {
        self.policy
    }

    /// Number of currently active concurrent sleeps.
    pub const fn active_sleeps(&self) -> u32 {
        self.active_sleeps
    }

    /// Whether this grant has been revoked (TIMER-11).
    pub const fn is_revoked(&self) -> bool {
        self.revoked
    }

    /// Revokes the grant so subsequent calls fail with [`TimerError::Denied`]
    /// (TIMER-11).
    pub fn revoke(&mut self) {
        self.revoked = true;
    }

    /// Checks whether a clock read (`now-monotonic-ms` / `now-wall-ms`) is
    /// allowed in `stage` (TIMER-9, TIMER-10).
    ///
    /// # Errors
    ///
    /// [`TimerError::Denied`] when revoked or outside an active clock stage.
    pub const fn check_clock(&self, stage: ExportStage) -> Result<(), TimerError> {
        if self.revoked || !stage.allows_timer_clock() {
            return Err(TimerError::Denied);
        }
        Ok(())
    }

    /// Authorizes and accounts for one concurrent `sleep` call
    /// (TIMER-1, TIMER-5, TIMER-6, TIMER-8).
    ///
    /// On `Ok(())`, callers must invoke [`TimerGrant::finish_sleep`] when the
    /// sleep resolves or is dropped.
    ///
    /// # Errors
    ///
    /// [`TimerError::Denied`], [`TimerError::InvalidDuration`], or
    /// [`TimerError::LimitReached`].
    pub fn begin_sleep(&mut self, stage: ExportStage, duration_ms: u64) -> Result<(), TimerError> {
        if self.revoked || !stage.allows_timer_sleep() {
            return Err(TimerError::Denied);
        }
        if duration_ms < self.policy.min_interval_ms {
            return Err(TimerError::InvalidDuration);
        }
        if self.active_sleeps >= self.policy.max_active {
            return Err(TimerError::LimitReached);
        }
        self.active_sleeps += 1;
        Ok(())
    }

    /// Releases one active sleep slot previously reserved by
    /// [`TimerGrant::begin_sleep`].
    pub fn finish_sleep(&mut self) {
        self.active_sleeps = self.active_sleeps.saturating_sub(1);
    }
}

/// Host port implementing the `timer-host` capability for one worker runtime.
///
/// The port is object-safe so `wasm-engine` can hold `Arc<dyn TimerPort>`.
pub trait TimerPort: Send + Sync {
    /// Returns monotonic milliseconds since worker process start (TIMER-2).
    fn now_monotonic_ms(&self) -> u64;

    /// Returns host Unix epoch time in milliseconds (TIMER-3).
    fn now_wall_ms(&self) -> u64;

    /// Sleeps for at least `duration_ms` milliseconds on the host monotonic
    /// clock.
    fn sleep(
        &self,
        duration_ms: u64,
    ) -> Pin<Box<dyn Future<Output = Result<(), TimerError>> + Send + '_>>;
}
