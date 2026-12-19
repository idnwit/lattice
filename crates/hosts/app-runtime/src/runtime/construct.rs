//! Worker runtime construction and configuration lifecycle.

use std::collections::{BTreeMap, BTreeSet};

use lattice_app_host::{AppHost, CreationFact};
use lattice_app_service::{AppService, Entropy};
use lattice_package_cache::{PackageCache, PackageStore};
use lattice_package_service::{PackageService, WorkerPackages};
use lattice_sync_state::Node;
use lattice_wasm_engine::WasmEngine;

use crate::error::RuntimeError;
use crate::instance_store::InstanceStore;
use crate::wiring::Wiring;
use crate::workspace::Workspace;
use crate::workspace_store::WorkspaceStore;

use super::proc_reconnect::ProcReconnect;
use super::retry::RetryState;
use super::{WorkerRuntime, fresh_incarnation};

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
            wiring: Wiring::new(engine)?,
            projects: BTreeSet::new(),
            reconciled: None,
            entropy,
            reconcile_retry: RetryState::new(),
            restore_retry: RetryState::new(),
            close_retry: RetryState::new(),
            local_work: false,
            held_fetch: None,
            pending_panes: Vec::new(),
            projects_ready: false,
            proc_socket: None,
            proc: None,
            proc_reconnect: ProcReconnect::new(),
            proc_snapshots: BTreeMap::new(),
            proc_subscribed: BTreeSet::new(),
            proc_closing: BTreeMap::new(),
            proc_close_retry: RetryState::new(),
            subscription_retry: RetryState::new(),
            prune_retry: RetryState::new(),
            next_ticks: BTreeMap::new(),
        })
    }

    /// Attaches the durable creation-fact store of
    /// `docs/specs/app_sdk/11-instance-recovery.md` and the facts loaded
    /// from it: every live pane-mode instance restarts with its unchanged
    /// `iid` once the project set is configured (IDR-3, IDR-4, IDR-5).
    pub fn with_instance_store(mut self, store: InstanceStore, facts: Vec<CreationFact>) -> Self {
        self.apps.host_mut().set_creation_fact_sink(Box::new(store));
        self.pending_panes = facts;
        self.sync_pending_facts_to_host();
        if !self.pending_panes.is_empty() && self.projects_ready {
            self.local_work = true;
        }
        self
    }
}
