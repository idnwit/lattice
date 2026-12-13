//! The single-owner worker app runtime.

use std::collections::BTreeSet;
use std::future::Future;
use std::num::NonZeroU64;
use std::time::Instant;

use lattice_app_host::{ActionOutcome, AppHost, AppHostError, ProjectId};
use lattice_app_package::PackageId;
use lattice_app_service::{AppService, ServicePump};
use lattice_link_contract::NodeId;
use lattice_package_cache::{PackageCache, PackageStore};
use lattice_package_service::{Fetch, PackageService, PkgPump, WorkerPackages};
use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, MethodRouter, RpcConn};
use lattice_sync_channel::{OwnerChannel, SyncChannelError};
use lattice_wasm_engine::WasmEngine;

use crate::wiring::{StateSchema, Wiring};

/// Work performed by one [`WorkerRuntime::pump`].
#[derive(Debug, Default)]
pub struct RuntimePump {
    /// Provisioning work; its `fetch` is the `pkg.get` to start now through
    /// [`WorkerRuntime::fetch_task`].
    pub packages: PkgPump,
    /// Reconciling actions applied after the available packages changed.
    pub reconciled: Vec<ActionOutcome>,
    /// Intent, instance, and sync work.
    pub service: ServicePump,
}

/// The worker app runtime: provisioning feeds reconciliation (PP-12,
/// IM-17), and the app service serves intents, instance calls, and sync.
///
/// One owner holds it and calls [`Self::pump`] after [`Self::ready`]
/// resolves. Like [`PackageService::pump`], a pump does synchronous cache
/// I/O and compiles new runners, so the owner runs where blocking is
/// allowed.
pub struct WorkerRuntime<S> {
    packages: PackageService<S>,
    apps: AppService,
    wiring: Wiring,
    projects: BTreeSet<ProjectId>,
    /// Available packages at the last reconcile; `None` forces one.
    reconciled: Option<BTreeSet<PackageId>>,
}

impl<S: PackageStore> WorkerRuntime<S> {
    /// A runtime over an opened worker cache that compiles runners with
    /// `engine`. Nothing runs until a deck offers its inventory.
    ///
    /// # Errors
    ///
    /// The app host failed to register `/instances`.
    pub fn new(cache: PackageCache<S>, engine: WasmEngine) -> Result<Self, AppHostError> {
        Ok(Self {
            packages: PackageService::new(WorkerPackages::new(cache)),
            apps: AppService::new(AppHost::new()?),
            wiring: Wiring::new(engine),
            projects: BTreeSet::new(),
            reconciled: None,
        })
    }

    /// Names the state schema of `app_id`; an app without one serves
    /// version 1 with no whole-tree validator (ID-27, SP-118).
    ///
    /// Register schemas before the first pump: wiring keeps the schema it
    /// saw first for each package.
    pub fn register_schema(&mut self, app_id: impl Into<String>, schema: StateSchema) {
        self.wiring.register_schema(app_id.into(), schema);
    }

    /// Replaces the worker project set that pane creation and project-mode
    /// reconciliation use (IR-19, IM-29).
    pub fn set_projects(&mut self, projects: BTreeSet<ProjectId>) {
        self.projects = projects;
        self.reconciled = None;
    }

    /// Registers the `pkg` methods for calls from `deck`, plus the `app`
    /// intent prefix, `instance.create`, and `instance.close`, on `router`.
    pub fn register<T>(&self, router: &mut MethodRouter<T>, deck: NodeId)
    where
        T: ReliableSendStream + 'static,
    {
        self.packages.register(router, deck);
        self.apps.register(router);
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
    /// available packages changed, then answers intents, instance calls,
    /// and sync traffic.
    ///
    /// Available packages are the desired inventory's cached ones (PP-10).
    /// A reconcile without fresh incarnations is skipped and retried on the
    /// next pump.
    ///
    /// # Errors
    ///
    /// A sync routing failure of [`AppService::pump`].
    pub fn pump(&mut self, now: Instant) -> Result<RuntimePump, SyncChannelError> {
        let packages = self.packages.pump(now);
        let reconciled = self.reconcile_if_changed();
        let service = self.apps.pump()?;
        Ok(RuntimePump {
            packages,
            reconciled,
            service,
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

    /// Resolves when [`Self::pump`] has work. Needs a tokio timer for the
    /// fetch deadline (PKR-17). Cancel-safe.
    pub async fn ready(&mut self) {
        tokio::select! {
            () = self.packages.ready() => {}
            () = self.apps.ready() => {}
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

    fn reconcile_if_changed(&mut self) -> Vec<ActionOutcome> {
        let available = self.available();
        if self.reconciled.as_ref() == Some(&available) {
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
        let Some(mut drawn) = incarnations(bound) else {
            return Vec::new();
        };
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

/// Unreachable: [`incarnations`] draws one value per possible action.
const FALLBACK_INCARNATION: NonZeroU64 = NonZeroU64::MAX;

/// `count` nonzero state-stream incarnations from the operating-system
/// random source (SP-73, ID-37); `None` when the source failed.
fn incarnations(count: usize) -> Option<Vec<NonZeroU64>> {
    let mut drawn = Vec::with_capacity(count);
    while drawn.len() < count {
        let mut bytes = [0_u8; 8];
        getrandom::fill(&mut bytes).ok()?;
        drawn.extend(NonZeroU64::new(u64::from_le_bytes(bytes)));
    }
    Some(drawn)
}
