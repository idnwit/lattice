//! The single-owner worker app runtime.

mod construct;
mod proc;
mod proc_convert;
mod proc_reconnect;
mod recovery;
mod retry;

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use lattice_app_host::{ActionOutcome, AppHost, CreationFact, PaneCloseMode, ProjectId};
use lattice_app_package::PackageId;
use lattice_app_service::{AppService, Entropy, ServicePump};
use lattice_link_contract::NodeId;
use lattice_package_cache::{PackageCache, PackageStore};
use lattice_package_service::{Fetch, PackageService, PkgPump, WorkerPackages};
use lattice_proc_host::{ProcService, RecoverySnapshot};
use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, MethodRouter, RpcConn, RpcError};
use lattice_sync_channel::{OwnerChannel, SyncChannelError};

use crate::error::RuntimeError;
use crate::projects::{FolderProbe, ProjectRoots, ProjectStore, Projects};
use crate::wiring::{StateSchema, Wiring};
use crate::workspace::Workspace;

use self::proc_reconnect::ProcReconnect;
use self::retry::RetryState;

/// Work performed by one [`WorkerRuntime::pump`].
#[derive(Debug, Default)]
pub struct RuntimePump {
    /// Provisioning work; its `fetch` is the `pkg.get` to start now through
    /// [`WorkerRuntime::fetch_task`].
    pub packages: PkgPump,
    /// Reconciling actions applied after the available packages changed.
    pub reconciled: Vec<ActionOutcome>,
    /// Stored pane-mode instances resolved at startup (IDR-4, IDR-5).
    pub restored: usize,
    /// Intent, instance, and sync work.
    pub service: ServicePump,
    /// `workspace.*` calls answered or reset.
    pub workspace_calls: usize,
    /// `project.*` calls answered or reset.
    pub project_calls: usize,
}

/// The worker app runtime: provisioning feeds reconciliation (PP-12,
/// IM-17), the app service serves intents, instance calls, and sync, and
/// the `/workspace` owner serves the `workspace.*` methods (WSPC-1).
///
/// One owner holds it and calls [`Self::pump`] after [`Self::ready`]
/// resolves. Like [`PackageService::pump`], a pump does synchronous cache
/// I/O and compiles new runners, so the owner runs where blocking is
/// allowed.
pub struct WorkerRuntime<S> {
    packages: PackageService<S>,
    apps: AppService,
    workspace: Workspace,
    /// `/projects` and `project.create`, once [`Self::with_projects`] ran.
    project_records: Option<Projects>,
    wiring: Wiring,
    projects: BTreeSet<ProjectId>,
    /// Available packages at the last reconcile; `None` forces one.
    reconciled: Option<BTreeSet<PackageId>>,
    /// Random source of reconcile incarnations (SP-73).
    entropy: Entropy,
    /// Reconcile retry deadline and backoff (SP-73).
    reconcile_retry: RetryState,
    /// Restore retry deadline and backoff (IDR-17).
    restore_retry: RetryState,
    /// Pending close retry deadline and backoff (IDR-20).
    close_retry: RetryState,
    /// Local host mutation awaits its pump.
    local_work: bool,
    /// A fetch pulled by a pump that then failed, handed out by the next
    /// pump instead of being dropped.
    held_fetch: Option<Fetch>,
    /// Stored pane-mode instances still awaiting restart (IDR-4, IDR-5).
    pending_panes: Vec<CreationFact>,
    /// Whether the worker project set has been configured.
    projects_ready: bool,
    /// Attached `latticed-proc` socket path, once configured at startup (LD-28).
    proc_socket: Option<PathBuf>,
    /// Connected process daemon service, once attached at startup (LD-28).
    proc: Option<ProcService>,
    /// Bounded-backoff reconnect state after IPC connection loss (LD-29).
    proc_reconnect: ProcReconnect,
    /// Retained journal snapshots read at startup or reconnect for subscription offsets.
    proc_snapshots: BTreeMap<String, RecoverySnapshot>,
    /// Instance ids with an active live journal subscription.
    proc_subscribed: BTreeSet<String>,
    /// Closing instances whose asynchronous close/wait/drop worker is
    /// running, with the requested mode.
    proc_closing: BTreeMap<String, PaneCloseMode>,
    /// Retry deadline for failed per-instance daemon closes.
    proc_close_retry: RetryState,
    /// Retry deadline for unavailable journal subscriptions.
    subscription_retry: RetryState,
    /// Retry deadline for failed placement pruning commits.
    prune_retry: RetryState,
    /// Next periodic `tick` deadline per live instance declaring
    /// `[runner].tick_interval_ms` (MF-65, WR-98).
    next_ticks: BTreeMap<String, Instant>,
}

impl<S: PackageStore> WorkerRuntime<S> {
    /// Names the state schema of `app_id`; an app without one serves
    /// version 1 with no whole-tree validator (ID-27, SP-118).
    ///
    /// Register schemas before the first pump: wiring keeps the schema it
    /// saw first for each package.
    pub fn register_schema(&mut self, app_id: impl Into<String>, schema: StateSchema) {
        self.wiring.register_schema(app_id.into(), schema);
    }

    /// Serves the loaded project records: `/projects` under a fresh
    /// incarnation, by snapshot (PJ-41, SP-123), and `project.create`
    /// through [`Self::register`], whose folder checks go through `probe`
    /// so they never block the owner (PJR-12). The store's ids become the
    /// project set, replacing any [`Self::set_projects`] fixture.
    ///
    /// # Errors
    ///
    /// The host failed to register `/projects`, for instance a second
    /// call, or the random source failed.
    pub fn with_projects(
        mut self,
        store: ProjectStore,
        probe: FolderProbe,
        roots: ProjectRoots,
    ) -> Result<Self, RuntimeError> {
        let incarnation = fresh_incarnation(&mut self.entropy)?;
        let ids = store.ids().clone();
        let folders = store.folders();
        self.wiring.set_fs_denied(roots.denied().to_vec());
        self.apps.host_mut().set_project_folders(folders);
        let records = Projects::new(self.apps.host_mut(), store, incarnation, probe, roots)?;
        self.project_records = Some(records);
        self.set_projects(ids);
        Ok(self)
    }

    /// Installs the bound project folder paths new pane instances use as
    /// their default working directory (PR-10).
    pub fn set_project_folders(&mut self, folders: BTreeMap<String, String>) {
        self.apps.host_mut().set_project_folders(folders);
    }

    /// Replaces the worker project set that pane creation and project-mode
    /// reconciliation use (IR-19, IM-29).
    pub fn set_projects(&mut self, projects: BTreeSet<ProjectId>) {
        self.projects = projects;
        self.projects_ready = true;
        self.reconciled = None;
        self.local_work = true;
    }

    /// Registers the `pkg` methods for calls from `deck`, plus the `app`
    /// intent prefix, `instance.create`, `instance.close`, and the
    /// `workspace.*` methods, on `router`.
    pub fn register<T>(&self, router: &mut MethodRouter<T>, deck: NodeId)
    where
        T: ReliableSendStream + 'static,
    {
        self.packages.register(router, deck);
        self.apps.register(router);
        self.workspace.register(router);
        if let Some(records) = &self.project_records {
            records.register(router);
        }
    }

    /// Accepts one inbound sync channel and returns its driver.
    ///
    /// # Errors
    ///
    /// The channel is refused per [`AppService::accept_sync`].
    pub fn accept_sync<T, R>(
        &mut self,
        channel: Channel<T, R>,
    ) -> Result<OwnerChannel<T, R>, SyncChannelError>
    where
        T: ReliableSendStream,
        R: ReliableRecvStream,
    {
        self.apps.accept_sync(channel)
    }

    /// The driver future of one inbound intent channel; see
    /// [`AppService::accept_intents`].
    pub fn accept_intents<T, R>(
        &self,
        channel: Channel<T, R>,
    ) -> impl Future<Output = Result<(), RpcError>> + use<S, T, R>
    where
        T: ReliableSendStream,
        R: ReliableRecvStream,
    {
        self.apps.accept_intents(channel)
    }

    /// Answers `pkg` calls and applies fetch results, reconciles when the
    /// available packages changed, applies queued `workspace.*` calls, then
    /// answers intents, instance calls, and sync traffic.
    ///
    /// Workspace answers are released after their commits are routed to
    /// sync channels, and even when that routing fails (WSR-19).
    ///
    /// Available packages are the desired inventory's cached ones (PP-10).
    /// A reconcile whose random source fails is deferred: [`Self::ready`]
    /// resolves at its retry, with a delay doubling from 10 ms to 1 s.
    ///
    /// # Errors
    ///
    /// A sync routing failure of [`AppService::pump`]. A fetch this pump
    /// already pulled is kept and handed out by the next pump.
    pub fn pump(&mut self, now: Instant) -> Result<RuntimePump, SyncChannelError> {
        self.local_work = false;
        let mut packages = self.packages.pump(now);
        let reconciled = self.reconcile_if_changed(now);
        let restored = self.restore_panes(now);
        let settled = self.workspace.pump(self.apps.host_mut(), &self.projects);
        let remaining_closes = self.retry_pending_closes(now);
        let project_calls = self.pump_projects();
        self.pump_proc_messages(now);
        self.pump_proc_reconnect(now);
        let service = self.apps.pump();
        self.start_pending_proc_closes(now);
        self.sync_proc_subscriptions(now);
        self.drain_placement_prunes(now);
        self.pump_ticks(now);
        let routed = self.apps.route_sync();
        if self.has_pending_closes() {
            if remaining_closes == 0 {
                self.close_retry.defer(now);
            }
        } else {
            self.close_retry.clear();
        }
        let workspace_calls = settled.release();
        packages.fetch = carry_fetch(packages.fetch, &mut self.held_fetch, &service);
        let service = service?;
        routed?;
        Ok(RuntimePump {
            packages,
            reconciled,
            restored,
            service,
            workspace_calls,
            project_calls,
        })
    }

    /// The task performing `fetch` over `conn`, the connection to
    /// [`Fetch::source`]; run it on the caller's executor.
    pub fn fetch_task<C>(
        &self,
        conn: RpcConn<C>,
        fetch: Fetch,
    ) -> impl Future<Output = ()> + use<C, S>
    where
        C: ReliableConn,
    {
        self.packages.fetch_task(conn, fetch)
    }

    /// Resolves when [`Self::pump`] has work: traffic, local host
    /// mutation, or a deferred reconcile retry. Needs a tokio timer for the
    /// fetch deadline (PKR-17) and the retry. Cancel-safe.
    pub async fn ready(&mut self) {
        if self.local_work {
            return;
        }
        let next_at = [
            self.reconcile_retry.next_at(),
            self.restore_retry.next_at(),
            self.close_retry.next_at(),
            self.proc_close_retry.next_at(),
            self.subscription_retry.next_at(),
            self.prune_retry.next_at(),
            self.proc_reconnect.next_at(),
            self.next_ticks.values().copied().min(),
        ]
        .into_iter()
        .flatten()
        .min();
        let retry = async move {
            match next_at {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        };
        let proc = self.proc.as_mut();
        let proc_ready = async move {
            match proc {
                Some(proc) => proc.ready().await,
                None => std::future::pending().await,
            }
        };
        let project_records = self.project_records.as_mut();
        let project_records = async move {
            match project_records {
                Some(records) => records.ready().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = self.packages.ready() => {}
            () = self.apps.ready() => {}
            () = self.workspace.ready() => {}
            () = project_records => {}
            () = proc_ready => {}
            () = retry => {}
        }
    }

    /// The app host: instances, directory, and state streams.
    pub const fn host(&self) -> &AppHost {
        self.apps.host()
    }

    /// The provisioning core: desired inventory, selection, and cache.
    pub const fn packages(&self) -> &WorkerPackages<S> {
        self.packages.core()
    }

    /// Ends the runtime and returns its cache, as a worker shutdown does.
    pub fn into_cache(self) -> PackageCache<S> {
        self.packages.into_core().into_cache()
    }

    fn pump_projects(&mut self) -> usize {
        let Some(records) = self.project_records.as_mut() else {
            return 0;
        };
        let pump = records.pump(self.apps.host_mut(), &self.workspace, &mut self.entropy);
        // PJ-33, PJ-52: created or removed projects update the project set and
        // trigger reconciliation of project-mode and removed instances.
        if !pump.created.is_empty() || !pump.removed.is_empty() {
            self.reconciled = None;
            self.local_work = true;
        }
        for id in pump.created {
            self.projects.insert(id);
        }
        for id in pump.removed {
            self.projects.remove(&id);
        }
        if pump.calls > 0 {
            self.local_work = true;
        }
        pump.calls
    }

    /// The desired inventory's cached packages.
    fn available(&self) -> BTreeSet<PackageId> {
        let core = self.packages.core();
        core.desired()
            .iter()
            .filter(|id| core.cache().get(id).is_some())
            .copied()
            .collect()
    }

    fn reconcile_if_changed(&mut self, now: Instant) -> Vec<ActionOutcome> {
        let available = self.available();
        if self.reconciled.as_ref() == Some(&available) {
            self.reconcile_retry.clear();
            return Vec::new();
        }
        if self.reconcile_retry.blocked(now) {
            return Vec::new();
        }
        let core = self.packages.core_mut();
        let (desired, selected) = self
            .wiring
            .wire(&available, |id| core.read(id).ok().flatten());
        // Each planned start or replace draws one incarnation: at most one
        // per scope, so one per wired package and project, plus the worker
        // scope.
        let bound = desired
            .len()
            .saturating_mul(self.projects.len().saturating_add(1));
        let Some(mut drawn) = incarnations(&mut self.entropy, bound) else {
            self.reconcile_retry.defer(now);
            return Vec::new();
        };
        core.set_selected(selected);
        let mut next = || drawn.pop().unwrap_or(FALLBACK_INCARNATION);
        let outcomes = self
            .apps
            .host_mut()
            .reconcile(&desired, self.projects.clone(), &mut next);
        if outcomes.iter().any(|(_, outcome)| outcome.is_err()) {
            self.reconcile_retry.defer(now);
        } else {
            self.reconcile_retry.clear();
            self.reconciled = Some(available);
        }
        outcomes
    }

    fn pump_ticks(&mut self, now: Instant) {
        let scheduled = self.apps.host().tick_due_instances();
        let live: BTreeSet<&str> = scheduled.iter().map(|(iid, _)| iid.as_str()).collect();
        self.next_ticks.retain(|iid, _| live.contains(iid.as_str()));
        for (iid, interval_ms) in scheduled {
            let interval = Duration::from_millis(interval_ms);
            let due_at = *self
                .next_ticks
                .entry(iid.clone())
                .or_insert_with(|| now + interval);
            if now >= due_at {
                if self.apps.host_mut().tick_instance(&iid).is_some() {
                    self.next_ticks.insert(iid, now + interval);
                } else {
                    self.next_ticks.remove(&iid);
                }
            }
        }
    }
}

/// The first delay before a deferred reconcile retries.
const MIN_RETRY_BACKOFF: Duration = Duration::from_millis(10);

/// The cap of the doubling retry delay.
const MAX_RETRY_BACKOFF: Duration = Duration::from_secs(1);

/// Unreachable: [`incarnations`] draws one value per possible action.
const FALLBACK_INCARNATION: NonZeroU64 = NonZeroU64::MAX;

/// Draws attempted for a nonzero stream incarnation; a zero draw
/// from a working source has odds of 2^-64.
const MAX_INCARNATION_DRAWS: usize = 4;

/// A fresh random stream incarnation from `entropy` (SP-64, SP-73).
pub(crate) fn fresh_incarnation(entropy: &mut Entropy) -> Result<NonZeroU64, RuntimeError> {
    for _ in 0..MAX_INCARNATION_DRAWS {
        let mut bytes = [0_u8; 8];
        if !entropy(&mut bytes) {
            return Err(RuntimeError::Entropy);
        }
        if let Some(incarnation) = NonZeroU64::new(u64::from_le_bytes(bytes)) {
            return Ok(incarnation);
        }
    }
    Err(RuntimeError::Entropy)
}

/// `count` nonzero state-stream incarnations from `entropy` (SP-73,
/// ID-37); `None` when the source failed.
fn incarnations(entropy: &mut Entropy, count: usize) -> Option<Vec<NonZeroU64>> {
    let mut drawn = Vec::with_capacity(count);
    while drawn.len() < count {
        let mut bytes = [0_u8; 8];
        if !entropy(&mut bytes) {
            return None;
        }
        drawn.extend(NonZeroU64::new(u64::from_le_bytes(bytes)));
    }
    Some(drawn)
}

/// The fetch a pump hands out: on `Err` the `pulled` fetch is held for the
/// next pump; on `Ok` a held fetch goes out first and a `pulled` one waits
/// its turn. The package core has one fetch in flight, so both are rare.
fn carry_fetch<F, T, E>(
    pulled: Option<F>,
    held: &mut Option<F>,
    result: &Result<T, E>,
) -> Option<F> {
    if result.is_err() {
        if pulled.is_some() {
            *held = pulled;
        }
        return None;
    }
    match held.take() {
        Some(first) => {
            *held = pulled;
            Some(first)
        }
        None => pulled,
    }
}

#[cfg(test)]
mod tests {
    use super::carry_fetch;

    // A fetch pulled by a pump that then fails is held, not dropped, and
    // the next pump hands it out.
    #[test]
    fn a_failed_pump_holds_its_pulled_fetch_for_the_next() {
        let mut held = None;
        let failed: Result<(), ()> = Err(());
        assert_eq!(
            carry_fetch(Some(7), &mut held, &failed),
            None,
            "case=failed"
        );
        assert_eq!(held, Some(7), "case=held");
        let ok: Result<(), ()> = Ok(());
        assert_eq!(
            carry_fetch(None, &mut held, &ok),
            Some(7),
            "case=handed out"
        );
        assert_eq!(held, None, "case=taken");
        assert_eq!(carry_fetch(Some(8), &mut held, &ok), Some(8), "case=fresh");
    }
}
