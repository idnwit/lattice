//! Synchronous owner-centered app host.

mod close;
mod commit;
mod directory;
mod facts;
mod intent;
mod process;
mod query;
mod reconcile;
mod reconnect;
mod recover;
mod start;
mod tick;

pub use process::ProcessEventOutcome;
pub use reconcile::ActionOutcome;
pub use reconnect::{ReconnectInstances, ReconnectOutcome};

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;
use std::path::PathBuf;

use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, Node};
use lattice_wasm_runtime::{IntentResult, MAX_INTENT_BYTES, parse_app_intent_method};
use lattice_workspace::{
    IDIR_MAX_INSTANCES, INSTANCES_STREAM, InstanceId, instance_state_stream_name,
    instances_registry_v1,
};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::facts::{CreationFact, CreationFactSink};
use crate::package::{AppPackage, DesiredPackage, validate_package};
use crate::process::{PaneCloseMode, ProcessRecovery, ProcessRecoverySource};
use crate::reconcile::{Desired, ProjectId};
use crate::slot::{InstanceShape, InstanceSlot};
use crate::status::InstanceStatus;

/// The `/instances` incarnation of [`AppHost::new`]: a host whose replicas
/// never outlive it, such as an in-process demo or a test.
const SINGLE_LIFETIME_INCARNATION: NonZeroU64 = NonZeroU64::MIN;
const DIRECTORY_SCHEMA_VERSION: u32 = 1;

/// Why a close is queued for retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PendingClose {
    /// A detach closed the last placement; cancelled if an attachment
    /// returns before the retry (IM-12, IDR-23). The retry keeps the close
    /// mode, so a kill never degrades to a close (WSPC-51).
    LastPlacement(crate::process::PaneCloseMode),
    /// An explicit close removal failed; retried regardless of placements
    /// (IR-17, IDR-20).
    Finish,
}

/// Synchronous worker app host owning sync streams and runner slots.
pub struct AppHost {
    owner: Owner,
    packages: BTreeMap<String, AppPackage>,
    instances: BTreeMap<String, InstanceSlot>,
    /// Latest selected desired packages (PP-44) by application id.
    desired: BTreeMap<String, DesiredPackage>,
    /// Latest selection view of `desired` for the reconciler.
    selection: Desired,
    /// Latest worker project set.
    projects: BTreeSet<ProjectId>,
    directory_error: Option<lattice_sync_owner::OwnerError>,
    host_error: Option<AppHostError>,
    /// Durable store written before pane-mode fact changes (IDR-3, IDR-11).
    fact_sink: Option<Box<dyn CreationFactSink>>,
    /// Stored facts awaiting restoration without a directory record yet
    /// (IDR-15, IDR-17); preserved by later store writes.
    pending_facts: BTreeMap<String, CreationFact>,
    /// Closes whose store write or directory commit failed and await retry.
    pending_closes: BTreeMap<String, PendingClose>,
    /// Retained journal snapshots keyed by instance id at startup.
    process_recoveries: BTreeMap<String, ProcessRecovery>,
    /// Bound project folder paths keyed by project id encoding.
    project_folders: BTreeMap<String, String>,
    /// Platform-owned scratch root for worker-mode instance working dirs.
    worker_scratch_root: Option<PathBuf>,
    /// Closing process-using instances awaiting daemon close/wait/drop.
    pending_proc_closes: VecDeque<(String, PaneCloseMode)>,
    /// Removed instances whose workspace placements await pruning (WSPC-43).
    pending_placement_prunes: BTreeSet<String>,
    /// Fresh daemon journal snapshot source for live runner recovery.
    recovery_source: Option<Box<dyn ProcessRecoverySource>>,
}

impl AppHost {
    /// Creates a host and registers empty `/instances` at tip 0 under
    /// incarnation 1.
    ///
    /// Only for a host whose replicas never outlive it, such as an
    /// in-process demo or a test: a worker process that restarts uses
    /// [`Self::with_incarnation`] (SP-64, SP-73).
    pub fn new() -> Result<Self, AppHostError> {
        Self::with_incarnation(SINGLE_LIFETIME_INCARNATION)
    }

    /// Creates a host and registers empty `/instances` at tip 0 under
    /// `incarnation`, which must be fresh for this owner lifetime: random or
    /// a durable epoch, never reused after a restart (SP-73, SP-88).
    pub fn with_incarnation(incarnation: NonZeroU64) -> Result<Self, AppHostError> {
        let mut owner = Owner::new();
        owner
            .register_stream(StreamSpec::memory(
                INSTANCES_STREAM,
                incarnation.get(),
                DIRECTORY_SCHEMA_VERSION,
                Node::Map(BTreeMap::new()),
                instances_registry_v1(),
            ))
            .map_err(AppHostError::Owner)?;
        Ok(Self {
            owner,
            packages: BTreeMap::new(),
            instances: BTreeMap::new(),
            desired: BTreeMap::new(),
            selection: Desired::new(),
            projects: BTreeSet::new(),
            directory_error: None,
            host_error: None,
            fact_sink: None,
            pending_facts: BTreeMap::new(),
            pending_closes: BTreeMap::new(),
            process_recoveries: BTreeMap::new(),
            project_folders: BTreeMap::new(),
            worker_scratch_root: None,
            pending_proc_closes: VecDeque::new(),
            pending_placement_prunes: BTreeSet::new(),
            recovery_source: None,
        })
    }

    /// Registers one immutable app package.
    pub fn register_package(&mut self, package: AppPackage) -> Result<(), AppHostError> {
        validate_package(&package)?;
        if self.packages.contains_key(&package.app_id) {
            return Err(AppHostError::DuplicatePackage {
                app_id: package.app_id,
            });
        }
        self.packages.insert(package.app_id.clone(), package);
        Ok(())
    }

    /// Starts one instance outside reconciliation with empty v1 create
    /// params, projected as worker mode with no project.
    ///
    /// The reconciler never touches such an instance. Scoped instances start
    /// through [`Self::reconcile`]; this path remains for host tests that
    /// run one runner without provisioning.
    pub fn start_instance(
        &mut self,
        app_id: &str,
        iid: InstanceId,
        incarnation: u64,
    ) -> Result<(), AppHostError> {
        let package =
            self.packages
                .get(app_id)
                .cloned()
                .ok_or_else(|| AppHostError::UnknownPackage {
                    app_id: app_id.to_owned(),
                })?;
        self.start_slot(
            &package,
            iid,
            incarnation,
            InstanceShape::unreconciled_worker(),
            false,
            package.process_using,
            package.queries.clone(),
        )
    }

    /// Inserts a `starting` slot, commits it, and runs initialization.
    #[expect(
        clippy::too_many_arguments,
        reason = "internal start path threads shape, persistence, process grant, and query metadata from three call sites"
    )]
    pub(super) fn start_slot(
        &mut self,
        package: &AppPackage,
        iid: InstanceId,
        incarnation: u64,
        shape: InstanceShape,
        persist_fact: bool,
        process_using: bool,
        queries: Vec<String>,
    ) -> Result<(), AppHostError> {
        if incarnation == 0 {
            return Err(AppHostError::Owner(
                lattice_sync_owner::OwnerError::ZeroIncarnation,
            ));
        }
        let key = iid.as_str().to_owned();
        if self.instances.contains_key(&key) {
            return Err(AppHostError::DuplicateInstance { iid: key });
        }
        if self.instances.len() >= IDIR_MAX_INSTANCES {
            return Err(AppHostError::TooManyInstances);
        }
        if persist_fact {
            self.persist_added_fact(&key, &shape, package)?;
        }
        self.insert_starting_slot(package, &key, shape, incarnation, process_using, queries);
        if let Err(error) = self.commit_directory() {
            // No runner or stream exists yet; removing the slot keeps the
            // iid and capacity unconsumed, matching the unchanged directory.
            self.instances.remove(&key);
            if persist_fact && let Err(rollback) = self.rollback_persisted_facts() {
                return Err(rollback);
            }
            return Err(AppHostError::Owner(error));
        }
        self.run_start_attempts(&iid, package, incarnation, &key)
    }

    /// Handles one platform intent method. `None` is the RPC reset outcome.
    pub fn handle_intent_method(&mut self, method: &str, payload: &[u8]) -> Option<IntentResult> {
        let parsed = parse_app_intent_method(method).ok()?;
        if payload.len() > MAX_INTENT_BYTES || !self.can_dispatch(&parsed) {
            return None;
        }
        let iid = parsed.iid.as_str().to_owned();
        let outcome = self.invoke_guest_intent(&iid, &parsed.action, payload);
        self.process_intent_outcome(&iid, outcome)
    }

    /// The owned sync owner engine.
    pub const fn owner(&self) -> &Owner {
        &self.owner
    }

    /// Mutably borrows the owned sync owner engine for outer channel driving.
    ///
    /// This boundary exists so the caller can pump sync channels:
    /// `open_channel`, `handle`, and `poll_outbound` of the sans-IO owner.
    /// The host remains the sole writer of stream content: registering,
    /// removing, or applying batches through this borrow violates host
    /// invariants and is outside the supported contract. Platform streams
    /// go through [`Self::register_platform_stream`] and
    /// [`Self::commit_platform_stream`].
    pub fn owner_mut(&mut self) -> &mut Owner {
        &mut self.owner
    }

    /// Registers one worker platform stream, such as `/workspace`, on the
    /// owned sync owner, so the same channels serve it beside `/instances`.
    ///
    /// # Errors
    ///
    /// [`AppHostError::ReservedStream`] for `/instances` or a name below it,
    /// or the owner's registration error.
    pub fn register_platform_stream(&mut self, spec: StreamSpec) -> Result<(), AppHostError> {
        reserve_check(&spec.name)?;
        self.owner
            .register_stream(spec)
            .map_err(AppHostError::Owner)
    }

    /// Commits one batch to a platform stream; its writer validated it.
    ///
    /// # Errors
    ///
    /// [`AppHostError::ReservedStream`] for the `/instances` family, or the
    /// owner's commit error, which leaves the stream unchanged.
    pub fn commit_platform_stream(
        &mut self,
        name: &str,
        batch: &Batch,
    ) -> Result<(), AppHostError> {
        reserve_check(name)?;
        self.owner.apply(name, batch).map_err(AppHostError::Owner)
    }

    /// Read-only status of one instance id encoding.
    pub fn instance_status(&self, iid: &str) -> Option<InstanceStatus> {
        let slot = self.instances.get(iid)?;
        Some(InstanceStatus {
            app_id: slot.app_id.clone(),
            package_id: slot.package_id.clone(),
            phase: slot.phase,
            failure_count: slot.failure_count,
            incarnation: slot.incarnation,
            has_live_runner: slot.runner.as_ref().is_some_and(|runner| !runner.is_dead()),
            stream_name: instance_state_stream_name(&InstanceId::new(iid)?),
        })
    }

    /// Last directory projection commit failure, when one occurred.
    pub const fn directory_error(&self) -> Option<&lattice_sync_owner::OwnerError> {
        self.directory_error.as_ref()
    }

    /// Last host-side transaction failure, when one occurred.
    pub const fn host_error(&self) -> Option<&AppHostError> {
        self.host_error.as_ref()
    }

    fn finish_intent_boundary(&mut self, iid: &str) -> bool {
        let result = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.finish_intent_transaction());
        match result {
            Some(Ok(())) => true,
            Some(Err(error)) => {
                self.host_error = Some(AppHostError::Runner(error));
                false
            }
            None => false,
        }
    }

    fn abort_intent_boundary(&mut self, iid: &str) -> bool {
        let result = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.abort_intent_transaction());
        match result {
            Some(Ok(())) => true,
            Some(Err(error)) => {
                self.host_error = Some(AppHostError::Runner(error));
                false
            }
            None => false,
        }
    }

    fn abort_boundary_then_fail(&mut self, iid: &str) {
        self.abort_intent_boundary(iid);
        self.fail_instance(iid, true);
    }

    fn valid_transaction_succeeded(&mut self, iid: &str) {
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.failure_count = 0;
        }
        // A later fully successful transaction supersedes the sticky record
        // of an earlier host-side transaction failure.
        self.host_error = None;
    }

    /// Discards the broken component, charges the guest when this failure is
    /// one of the WR-26 guest failure classes, and re-instantiates through the
    /// recovery transaction while the budget lasts.
    ///
    /// The instance enters phase `failed` only when consecutive guest failures
    /// exhaust `MAX_CONSECUTIVE_RUNNER_FAILURES` (WR-55) or when a host-side
    /// engine or contract failure makes continuation impossible. A successful
    /// recovery resets the consecutive failure count (WR-29) and leaves the
    /// live phase unchanged, so a recovered instance commits no directory
    /// change at all.
    fn fail_instance(&mut self, iid: &str, charge_guest: bool) {
        if let Some(slot) = self.instances.get_mut(iid) {
            if charge_guest {
                slot.failure_count = slot.failure_count.saturating_add(1);
            }
            slot.runner = None;
        }
        if charge_guest {
            self.recover_instance(iid);
        }
        if let Some(slot) = self.instances.get_mut(iid)
            && slot.runner.is_none()
        {
            slot.phase = InstancePhase::Failed;
        }
        if let Err(error) = self.commit_directory() {
            self.directory_error = Some(error);
        }
    }
}

/// Refuses the `/instances` stream family, which only the host writes.
fn reserve_check(name: &str) -> Result<(), AppHostError> {
    let reserved = name == INSTANCES_STREAM
        || name
            .strip_prefix(INSTANCES_STREAM)
            .is_some_and(|rest| rest.starts_with('/'));
    if reserved {
        return Err(AppHostError::ReservedStream {
            name: name.to_owned(),
        });
    }
    Ok(())
}
