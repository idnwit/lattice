//! Synchronous owner-centered app host.

mod facts;
mod intent;
mod reconcile;
mod recover;
mod start;

pub use reconcile::ActionOutcome;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, Node};
use lattice_wasm_runtime::{IntentResult, MAX_INTENT_BYTES, parse_app_intent_method};
use lattice_workspace::{
    IDIR_MAX_INSTANCES, INSTANCES_STREAM, InstanceId, instance_state_stream_name,
    instances_registry_v1,
};

use crate::directory::{InstancePhase, instance_record};
use crate::error::AppHostError;
use crate::facts::{CreationFact, CreationFactSink};
use crate::package::{AppPackage, DesiredPackage, validate_package};
use crate::reconcile::{Desired, ProjectId};
use crate::slot::{InstanceShape, InstanceSlot};
use crate::state_batch::root_set_batch;
use crate::status::InstanceStatus;

/// The `/instances` incarnation of [`AppHost::new`]: a host whose replicas
/// never outlive it, such as an in-process demo or a test.
const SINGLE_LIFETIME_INCARNATION: NonZeroU64 = NonZeroU64::MIN;
const DIRECTORY_SCHEMA_VERSION: u32 = 1;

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
    /// Last-placement closes whose store write or directory commit failed
    /// and await retry.
    pending_closes: BTreeSet<String>,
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
            pending_closes: BTreeSet::new(),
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
        )
    }

    /// Inserts a `starting` slot, commits it, and runs initialization.
    pub(super) fn start_slot(
        &mut self,
        package: &AppPackage,
        iid: InstanceId,
        incarnation: u64,
        shape: InstanceShape,
        persist_fact: bool,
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
        self.insert_starting_slot(package, &key, shape, incarnation);
        if let Err(error) = self.commit_directory() {
            // No runner or stream exists yet; removing the slot keeps the
            // iid and capacity unconsumed, matching the unchanged directory.
            self.instances.remove(&key);
            if persist_fact && let Err(rollback) = self.rollback_persisted_facts() {
                return Err(rollback);
            }
            return Err(AppHostError::Owner(error));
        }
        self.run_initialization_attempts(&iid, package, incarnation, &key)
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

    fn finish_boundary_then_fail(&mut self, iid: &str) {
        self.finish_intent_boundary(iid);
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

    pub(super) fn commit_directory(&mut self) -> Result<(), lattice_sync_owner::OwnerError> {
        self.commit_directory_projection(self.directory_projection())
    }

    /// Commits one wholesale directory projection, skipping the apply when the
    /// projection is identical to the already committed directory state.
    ///
    /// A successful commit clears the sticky directory error. A failed commit
    /// records the sticky error and leaves the committed directory unchanged.
    /// Callers that set a slot phase before committing, such as `fail_instance`
    /// and `fail_start` with phase `failed`, keep that phase in host memory
    /// while the committed directory still shows the earlier phase. Only the
    /// `Running` transition of start commits through `directory_projection_with`
    /// first, before the slot receives its runner or committed state. A failed
    /// commit there is a host failure (WH-43): the runner is dropped uncharged,
    /// the instance state stream is removed, and the slot enters `failed`
    /// through `fail_start`, which attempts the `failed` commit in turn.
    pub(super) fn commit_directory_projection(
        &mut self,
        projection: Node,
    ) -> Result<(), lattice_sync_owner::OwnerError> {
        if self.owner.state(INSTANCES_STREAM) == Some(&projection) {
            self.directory_error = None;
            return Ok(());
        }
        let batch = root_set_batch(projection);
        match self.owner.apply(INSTANCES_STREAM, &batch) {
            Ok(()) => {
                self.directory_error = None;
                Ok(())
            }
            Err(error) => {
                self.directory_error = Some(error.clone());
                Err(error)
            }
        }
    }

    fn directory_projection(&self) -> Node {
        self.directory_projection_with(None)
    }

    /// Projects the directory without `iid`, for a removal commit.
    pub(super) fn directory_projection_without(&self, iid: &str) -> Node {
        let entries = self
            .instances
            .iter()
            .filter(|(key, _)| key.as_str() != iid)
            .map(|(key, slot)| {
                (
                    key.clone(),
                    instance_record(&slot.app_id, &slot.package_id, &slot.shape, slot.phase),
                )
            })
            .collect();
        Node::Map(entries)
    }

    /// Projects the directory, optionally as if one slot already carried one
    /// phase. The override lets the host commit a phase transition before the
    /// slot itself is marked, so a failed commit never leaves the internal
    /// slot ahead of the committed directory.
    pub(super) fn directory_projection_with(
        &self,
        phase_override: Option<(&str, InstancePhase)>,
    ) -> Node {
        let entries = self
            .instances
            .iter()
            .map(|(iid, slot)| {
                let phase = match phase_override {
                    Some((key, phase)) if key == iid => phase,
                    _ => slot.phase,
                };
                (
                    iid.clone(),
                    instance_record(&slot.app_id, &slot.package_id, &slot.shape, phase),
                )
            })
            .collect();
        Node::Map(entries)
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
