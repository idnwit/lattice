//! The single-owner worker app runtime.

mod recovery;

use std::collections::BTreeSet;
use std::future::Future;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

use lattice_app_host::{ActionOutcome, AppHost, CreationFact, ProjectId};
use lattice_app_package::PackageId;
use lattice_app_service::{AppService, Entropy, ServicePump};
use lattice_link_contract::NodeId;
use lattice_package_cache::{PackageCache, PackageStore};
use lattice_package_service::{Fetch, PackageService, PkgPump, WorkerPackages};
use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, MethodRouter, RpcConn};
use lattice_sync_channel::{OwnerChannel, SyncChannelError};
use lattice_sync_state::Node;
use lattice_wasm_engine::WasmEngine;

use crate::error::RuntimeError;
use crate::instance_store::InstanceStore;
use crate::projects::{FolderProbe, ProjectRoots, ProjectStore, Projects};
use crate::wiring::{StateSchema, Wiring};
use crate::workspace::Workspace;
use crate::workspace_store::WorkspaceStore;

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
    /// `project.create` calls answered.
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
    /// When a reconcile deferred by a failed random source retries.
    retry_at: Option<Instant>,
    /// The delay before the next deferred retry, doubling to its cap.
    backoff: Duration,
    /// Local host mutation awaits its pump.
    local_work: bool,
    /// A fetch pulled by a pump that then failed, handed out by the next
    /// pump instead of being dropped.
    held_fetch: Option<Fetch>,
    /// Stored pane-mode instances still awaiting restart (IDR-4, IDR-5).
    pending_panes: Vec<CreationFact>,
    /// Whether the worker project set has been configured.
    projects_ready: bool,
}

impl<S: PackageStore> WorkerRuntime<S> {
    /// A runtime over an opened worker cache that compiles runners with
    /// `engine`. Nothing runs until a deck offers its inventory; the
    /// workspace starts empty (WSPC-18).
    ///
    /// # Errors
    ///
    /// The app host failed to register `/instances` or `/workspace`, or the
    /// random source failed.
    pub fn new(cache: PackageCache<S>, engine: WasmEngine) -> Result<Self, RuntimeError> {
        Self::with_entropy(cache, engine, Box::new(|out| getrandom::fill(out).is_ok()))
    }

    /// Like [`Self::new`], with an injected random source for the
    /// `/instances`, `/workspace`, and reconcile incarnations; it must be random, never a
    /// per-process counter (SP-73). A source that fails during a reconcile
    /// defers it (see [`Self::pump`]).
    ///
    /// The first two draws are the `/instances` and `/workspace`
    /// incarnations: every runtime is a fresh owner lifetime, so even a
    /// durable stream serves under a fresh incarnation and each deck
    /// replica takes a snapshot (SP-64, SP-88, LD-14, SP-123).
    ///
    /// # Errors
    ///
    /// The app host failed to register `/instances` or `/workspace`, or the
    /// random source failed to draw the `/instances` or `/workspace`
    /// incarnation.
    pub fn with_entropy(
        cache: PackageCache<S>,
        engine: WasmEngine,
        entropy: Entropy,
    ) -> Result<Self, RuntimeError> {
        Self::build(cache, engine, entropy, None, None)
    }

    /// Like [`Self::with_entropy`], but `/workspace` is durable per
    /// `docs/specs/app_sdk/14-workspace-store.md`: `tree` is the loaded
    /// store tree, `None` when the absent store file is an empty workspace
    /// (WST-7), and every workspace action writes `store` before its
    /// delta publishes (WST-3, WST-9).
    ///
    /// # Errors
    ///
    /// The errors of [`Self::with_entropy`], or a store tree that fails
    /// to parse into the workspace model.
    pub fn with_workspace_store(
        cache: PackageCache<S>,
        engine: WasmEngine,
        entropy: Entropy,
        store: WorkspaceStore,
        tree: Option<Node>,
    ) -> Result<Self, RuntimeError> {
        Self::build(cache, engine, entropy, Some(store), tree)
    }

    /// Like [`Self::with_workspace_store`], drawing every incarnation
    /// from the operating system random source.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::with_workspace_store`].
    pub fn new_workspace_store(
        cache: PackageCache<S>,
        engine: WasmEngine,
        store: WorkspaceStore,
        tree: Option<Node>,
    ) -> Result<Self, RuntimeError> {
        Self::with_workspace_store(
            cache,
            engine,
            Box::new(|out| getrandom::fill(out).is_ok()),
            store,
            tree,
        )
    }

    fn build(
        cache: PackageCache<S>,
        engine: WasmEngine,
        mut entropy: Entropy,
        store: Option<WorkspaceStore>,
        tree: Option<Node>,
    ) -> Result<Self, RuntimeError> {
        let instances = fresh_incarnation(&mut entropy)?;
        let mut apps = AppService::new(AppHost::with_incarnation(instances)?);
        let incarnation = fresh_incarnation(&mut entropy)?;
        let workspace = match store {
            Some(store) => Workspace::durable(apps.host_mut(), incarnation, store, tree.as_ref())?,
            None => Workspace::new(apps.host_mut(), incarnation)?,
        };
        Ok(Self {
            packages: PackageService::new(WorkerPackages::new(cache)),
            apps,
            workspace,
            project_records: None,
            wiring: Wiring::new(engine),
            projects: BTreeSet::new(),
            reconciled: None,
            entropy,
            retry_at: None,
            backoff: MIN_RETRY_BACKOFF,
            local_work: false,
            held_fetch: None,
            pending_panes: Vec::new(),
            projects_ready: false,
        })
    }

    /// Attaches the durable creation-fact store of
    /// `docs/specs/app_sdk/11-instance-recovery.md` and the facts loaded
    /// from it: every live pane-mode instance restarts with its unchanged
    /// `iid` once the project set is configured (IDR-3, IDR-4, IDR-5).
    pub fn with_instance_store(mut self, store: InstanceStore, facts: Vec<CreationFact>) -> Self {
        self.apps.host_mut().set_creation_fact_sink(Box::new(store));
        self.pending_panes = facts;
        if !self.pending_panes.is_empty() && self.projects_ready {
            self.local_work = true;
        }
        self
    }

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
        let records = Projects::new(self.apps.host_mut(), store, incarnation, probe, roots)?;
        self.project_records = Some(records);
        self.set_projects(ids);
        Ok(self)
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
        let restored = self.restore_panes(now);
        let reconciled = self.reconcile_if_changed(now);
        let settled = self.workspace.pump(self.apps.host_mut(), &self.projects);
        let created = match self.project_records.as_mut() {
            Some(records) => {
                let pump = records.pump(self.apps.host_mut(), &mut self.entropy);
                let project_calls = pump.calls;
                // PJ-33: a created project joins the project set and starts
                // reconciliation of its project-mode instances.
                if !pump.created.is_empty() {
                    self.reconciled = None;
                    self.local_work = true;
                }
                for id in pump.created {
                    self.projects.insert(id);
                }
                if project_calls > 0 {
                    self.local_work = true;
                }
                project_calls
            }
            None => 0,
        };
        let project_calls = created;
        let service = self.apps.pump();
        let workspace_calls = settled.release();
        packages.fetch = carry_fetch(packages.fetch, &mut self.held_fetch, &service);
        Ok(RuntimePump {
            packages,
            reconciled,
            restored,
            service: service?,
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
        let retry_at = self.retry_at;
        let retry = async move {
            match retry_at {
                Some(at) => tokio::time::sleep_until(at.into()).await,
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
            return Vec::new();
        }
        if self.retry_at.is_some_and(|at| now < at) {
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
            self.retry_at = Some(now + self.backoff);
            self.backoff = self.backoff.saturating_mul(2).min(MAX_RETRY_BACKOFF);
            return Vec::new();
        };
        self.retry_at = None;
        self.backoff = MIN_RETRY_BACKOFF;
        core.set_selected(selected);
        let mut next = || drawn.pop().unwrap_or(FALLBACK_INCARNATION);
        let outcomes = self
            .apps
            .host_mut()
            .reconcile(&desired, self.projects.clone(), &mut next);
        self.reconciled = Some(available);
        outcomes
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
