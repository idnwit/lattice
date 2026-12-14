//! The session-side driving glue of the creation sequencer: starting
//! calls through the typed [`PlatformRpc`] client, advancing machines on
//! outcomes and session-owned confirmed replica state, and the rebind
//! failure rule. No sequence ever mutates the deck model.

use lattice_deck_model::DeckModel;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_workspace::{
    InstanceCloseRequest, InstanceCreateRequest, InstanceId, PlacementAttachRequest,
    TabCreateRequest, WorkspaceError,
};

use std::task::Context;

use super::machine::{CreateEntry, InFlight, Step};
use super::{
    CreateError, CreateId, CreatePhase, CreateRequest, CreateStartError, CreateState,
    CreateTargetKind, MAX_ACTIVE_CREATES, valid_workspace_id,
};
use crate::platform::{PlatformOutcome, PlatformRpc};
use crate::session::DeckSession;

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Starts one create-then-attach sequence of AP-7/AP-12 and returns
    /// its deterministic id. The first call task appears in
    /// [`DeckSession::take_tasks`]; the host drives the sequence by pumping
    /// the session as usual.
    ///
    /// # Errors
    ///
    /// [`CreateStartError::Busy`] when [`MAX_ACTIVE_CREATES`] sequences are
    /// active; nothing is queued.
    pub fn create_instance(
        &mut self,
        request: CreateRequest,
    ) -> Result<CreateId, CreateStartError> {
        if self.creates.active() >= MAX_ACTIVE_CREATES {
            return Err(CreateStartError::Busy);
        }
        let target = request.target().clone();
        let tab = target.tab().map(str::to_owned);
        let platform = PlatformRpc::new(RpcConn::new(self.rpc.conn().clone()));
        let (reply, task) = platform.instance_create(InstanceCreateRequest {
            app: request.app().to_owned(),
            project: request.project().to_owned(),
        });
        self.tasks.push(task);
        let id = self.creates.next;
        self.creates.next += 1;
        self.creates.entries.insert(
            id,
            CreateEntry {
                target,
                step: Step::InstanceCreate(InFlight::new(reply)),
                instance: None,
                tab,
                placement: None,
                attach_error: None,
            },
        );
        Ok(CreateId(id))
    }

    /// The current inspection snapshot of one sequence, or `None` for an
    /// unknown or forgotten id.
    pub fn create_state(&self, id: CreateId) -> Option<CreateState> {
        self.creates.entries.get(&id.0).map(CreateEntry::state)
    }

    /// Forgets one terminal sequence. Active sequences are never forgotten:
    /// dropping their calls would be silent abandonment, and they fail
    /// transport-class at the latest when the connection rebinds.
    ///
    /// Returns whether the entry was removed.
    pub fn forget_create(&mut self, id: CreateId) -> bool {
        let terminal = self
            .creates
            .entries
            .get(&id.0)
            .is_some_and(|entry| entry.step.terminal());
        terminal && self.creates.entries.remove(&id.0).is_some()
    }

    /// Advances every sequence as far as confirmed state and call outcomes
    /// allow; never blocks. Runs after the replica ingestion of the pump,
    /// so confirmations are observed in the same pass.
    pub(crate) fn pump_creates(&mut self, model: &DeckModel) {
        let ids: Vec<u64> = self.creates.entries.keys().copied().collect();
        for id in ids {
            while self.advance_create(id, model) {}
        }
        self.creates.prune_terminal();
    }

    /// Registers the wakeup of every in-flight sequence call.
    pub(crate) fn creates_ready(&mut self, cx: &mut Context<'_>) -> bool {
        self.creates
            .entries
            .values_mut()
            .any(|entry| entry.poll_ready(cx).is_ready())
    }

    /// Fails one active sequence as an unknown transport-class outcome, so a
    /// host that loses its connection or binding can settle the picker without
    /// retrying or guessing. A sequence compensating a typed attachment
    /// failure keeps that typed failure at `Attach` per AP-11; terminal
    /// sequences are left unchanged and return `false`.
    pub fn fail_create_unknown(&mut self, id: CreateId) -> bool {
        let Some(entry) = self.creates.entries.get_mut(&id.0) else {
            return false;
        };
        if entry.step.terminal() {
            return false;
        }
        match entry.attach_error {
            Some(error) => entry.fail_at(CreateError::Workspace(error), CreatePhase::Attach),
            None => {
                let stage = entry.step.phase();
                entry.fail_at(CreateError::Unknown, stage);
            }
        }
        self.creates.prune_terminal();
        true
    }

    /// Rebind fails every active sequence as transport-class: no outcome
    /// inference and no resume across connections. Known instance ids stay
    /// preserved in the failure state, and a sequence compensating a typed
    /// attach rejection keeps that typed failure at `Attach`.
    pub(crate) fn fail_creates_transport(&mut self) {
        for entry in self.creates.entries.values_mut() {
            if !entry.step.terminal() {
                match entry.attach_error {
                    Some(error) => {
                        entry.fail_at(CreateError::Workspace(error), CreatePhase::Attach);
                    }
                    None => entry.fail(CreateError::Unknown),
                }
            }
        }
        self.creates.prune_terminal();
    }

    /// One machine step of sequence `id`; returns whether it moved, so the
    /// pump loops until the sequence waits on the network or a replica.
    fn advance_create(&mut self, id: u64, model: &DeckModel) -> bool {
        let phase = match self.creates.entries.get(&id) {
            Some(entry) => entry.step.phase(),
            None => return false,
        };
        match phase {
            CreatePhase::InstanceCreate => self.advance_instance_create(id),
            CreatePhase::InstanceConfirm => self.advance_instance_confirmed(id, model),
            CreatePhase::TabCreate => self.advance_tab_create(id),
            CreatePhase::TabConfirm => self.advance_tab_confirmed(id, model),
            CreatePhase::Attach => self.advance_attach(id),
            CreatePhase::PlacementConfirm => self.advance_placement_confirmed(id, model),
            CreatePhase::CloseInstance => self.advance_close(id),
            CreatePhase::Created | CreatePhase::Failed => false,
        }
    }

    fn advance_instance_create(&mut self, id: u64) -> bool {
        let outcome = self
            .creates
            .entries
            .get_mut(&id)
            .and_then(|entry| match &mut entry.step {
                Step::InstanceCreate(call) => call.take_done(),
                _ => None,
            });
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            PlatformOutcome::Ok(raw) => match InstanceId::new(&raw) {
                Some(instance) => {
                    if let Some(entry) = self.creates.entries.get_mut(&id) {
                        entry.instance = Some(instance);
                        entry.step = Step::InstanceConfirm;
                    }
                    true
                }
                // A canonically decoding answer whose id violates ID-25
                // cannot name a correlatable object: conservative unknown.
                None => self.fail_create(id, CreateError::Unknown),
            },
            PlatformOutcome::Rejected(error) => self.fail_create(id, CreateError::Instance(error)),
            PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                self.fail_create(id, CreateError::Unknown)
            }
        }
    }

    fn advance_instance_confirmed(&mut self, id: u64, model: &DeckModel) -> bool {
        let Some(instance) = self.instance_of(id) else {
            return false;
        };
        if !model.has_instance(&self.worker, &instance) {
            return false;
        }
        let target = self
            .creates
            .entries
            .get(&id)
            .map(|entry| entry.target.clone());
        match target.map(|target| target.kind) {
            Some(CreateTargetKind::NewTab { session, title }) => {
                let platform = PlatformRpc::new(RpcConn::new(self.rpc.conn().clone()));
                let (reply, task) = platform.tab_create(TabCreateRequest { session, title });
                self.tasks.push(task);
                if let Some(entry) = self.creates.entries.get_mut(&id) {
                    entry.step = Step::TabCreate(InFlight::new(reply));
                }
                true
            }
            Some(CreateTargetKind::ExistingTab { .. }) => self.start_attach(id),
            None => false,
        }
    }

    fn advance_tab_create(&mut self, id: u64) -> bool {
        let outcome = self
            .creates
            .entries
            .get_mut(&id)
            .and_then(|entry| match &mut entry.step {
                Step::TabCreate(call) => call.take_done(),
                _ => None,
            });
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            PlatformOutcome::Ok(tab) if valid_workspace_id(&tab) => {
                if let Some(entry) = self.creates.entries.get_mut(&id) {
                    entry.tab = Some(tab);
                    entry.step = Step::TabConfirm;
                }
                true
            }
            // A rejected tab creation leaves the created instance without a
            // placement. AP-11 covers attachment failure only, so whether
            // this instance closes is an open owner question; the sequence
            // conservatively keeps it and reports the typed failure.
            PlatformOutcome::Rejected(error) => self.fail_create(id, CreateError::Workspace(error)),
            PlatformOutcome::Ok(_) | PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                self.fail_create(id, CreateError::Unknown)
            }
        }
    }

    fn advance_tab_confirmed(&mut self, id: u64, model: &DeckModel) -> bool {
        let confirmed = self.creates.entries.get(&id).and_then(|entry| {
            let tab = entry.tab.clone()?;
            let session = entry.target.session()?.to_owned();
            model.has_tab(&self.worker, &session, &tab).then_some(())
        });
        match confirmed {
            Some(()) => self.start_attach(id),
            None => false,
        }
    }

    fn advance_attach(&mut self, id: u64) -> bool {
        let outcome = self
            .creates
            .entries
            .get_mut(&id)
            .and_then(|entry| match &mut entry.step {
                Step::Attach(call) => call.take_done(),
                _ => None,
            });
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            PlatformOutcome::Ok(placement) if valid_workspace_id(&placement) => {
                if let Some(entry) = self.creates.entries.get_mut(&id) {
                    entry.placement = Some(placement);
                    entry.step = Step::PlacementConfirm;
                }
                true
            }
            // AP-11, safe interpretation pending owner confirmation: only a
            // definitive typed rejection proves the attach did not apply, so
            // only then the deck closes the created instance. Unknown
            // outcomes never auto-close because the placement may exist.
            PlatformOutcome::Rejected(error) => self.start_close(id, error),
            PlatformOutcome::Ok(_) | PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                self.fail_create(id, CreateError::Unknown)
            }
        }
    }

    fn advance_placement_confirmed(&mut self, id: u64, model: &DeckModel) -> bool {
        let confirmed = self.creates.entries.get(&id).and_then(|entry| {
            let tab = entry.tab.clone()?;
            let placement = entry.placement.clone()?;
            let instance = entry.instance.as_ref()?;
            model
                .has_placement_for(&self.worker, &tab, &placement, instance)
                .then_some(())
        });
        if confirmed.is_some() {
            if let Some(entry) = self.creates.entries.get_mut(&id) {
                entry.step = Step::Created;
            }
            true
        } else {
            false
        }
    }

    fn advance_close(&mut self, id: u64) -> bool {
        let outcome = self
            .creates
            .entries
            .get_mut(&id)
            .and_then(|entry| match &mut entry.step {
                Step::CloseInstance(call) => call.take_done(),
                _ => None,
            });
        if outcome.is_none() {
            return false;
        }
        // The close outcome never changes the failure: its own loss is
        // transport-class and the typed attach rejection stays the stable
        // error class of the sequence. The close is attempted exactly once.
        let error = self
            .creates
            .entries
            .get(&id)
            .and_then(|entry| entry.attach_error);
        match error {
            // The failure stage stays `Attach`: the close is the
            // compensation of the attachment failure, not its own stage.
            Some(error) => {
                if let Some(entry) = self.creates.entries.get_mut(&id) {
                    entry.fail_at(CreateError::Workspace(error), CreatePhase::Attach);
                }
                true
            }
            None => false,
        }
    }

    fn start_attach(&mut self, id: u64) -> bool {
        let ready = self
            .creates
            .entries
            .get(&id)
            .and_then(|entry| Some((entry.instance.clone()?, entry.tab.clone()?)));
        let Some((instance, tab)) = ready else {
            return false;
        };
        let platform = PlatformRpc::new(RpcConn::new(self.rpc.conn().clone()));
        let (reply, task) = platform.placement_attach(PlacementAttachRequest {
            tab,
            instance: instance.as_str().to_owned(),
        });
        self.tasks.push(task);
        if let Some(entry) = self.creates.entries.get_mut(&id) {
            entry.step = Step::Attach(InFlight::new(reply));
        }
        true
    }

    fn start_close(&mut self, id: u64, error: WorkspaceError) -> bool {
        let instance = self.instance_of(id);
        let Some(instance) = instance else {
            return false;
        };
        let platform = PlatformRpc::new(RpcConn::new(self.rpc.conn().clone()));
        let (reply, task) = platform.instance_close(InstanceCloseRequest {
            iid: instance.as_str().to_owned(),
        });
        self.tasks.push(task);
        if let Some(entry) = self.creates.entries.get_mut(&id) {
            entry.attach_error = Some(error);
            entry.step = Step::CloseInstance(InFlight::new(reply));
        }
        true
    }

    fn instance_of(&self, id: u64) -> Option<InstanceId> {
        self.creates.entries.get(&id)?.instance.clone()
    }

    fn fail_create(&mut self, id: u64, error: CreateError) -> bool {
        if let Some(entry) = self.creates.entries.get_mut(&id) {
            entry.fail(error);
        }
        true
    }
}
