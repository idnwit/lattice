//! The per-sequence machine: in-flight call slots, steps, entries, and
//! the ordinal-keyed table. Pure state; the driving glue lives in
//! `drive.rs`.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::task::{Context, Poll};

use lattice_workspace::{InstanceError, InstanceId, WorkspaceError};

use super::{
    CreateError, CreateFailure, CreatePhase, CreateState, CreateTarget, MAX_TERMINAL_CREATES,
};
use crate::platform::{CallReceiver, PlatformOutcome};

/// One in-flight platform call of a sequence: receiver plus its outcome
/// once resolved, exactly like the intent queue's in-flight slot.
pub(super) struct InFlight<T, E> {
    reply: CallReceiver<T, E>,
    done: Option<PlatformOutcome<T, E>>,
}

impl<T, E> InFlight<T, E> {
    pub(super) fn new(reply: CallReceiver<T, E>) -> Self {
        Self { reply, done: None }
    }

    /// A closed receiver is an unknown transport-class outcome: the call
    /// task was dropped, which is local abandonment, never proof the action
    /// did not apply.
    pub(super) fn poll_done(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.is_none() {
            match Pin::new(&mut self.reply).poll(cx) {
                Poll::Ready(outcome) => {
                    self.done = Some(outcome.unwrap_or(PlatformOutcome::Transport));
                }
                Poll::Pending => return Poll::Pending,
            }
        }
        Poll::Ready(())
    }

    pub(super) fn take_done(&mut self) -> Option<PlatformOutcome<T, E>> {
        use std::task::Waker;
        (self.poll_done(&mut Context::from_waker(Waker::noop())) == Poll::Ready(()))
            .then(|| self.done.take())
            .flatten()
    }
}

/// The machine step of one sequence; terminal steps carry their data.
pub(super) enum Step {
    InstanceCreate(InFlight<String, InstanceError>),
    InstanceConfirm,
    TabCreate(InFlight<String, WorkspaceError>),
    TabConfirm,
    Attach(InFlight<String, WorkspaceError>),
    PlacementConfirm,
    CloseInstance(InFlight<(), InstanceError>),
    Created,
    Failed(CreateFailure),
}

impl Step {
    pub(super) fn phase(&self) -> CreatePhase {
        match self {
            Self::InstanceCreate(_) => CreatePhase::InstanceCreate,
            Self::InstanceConfirm => CreatePhase::InstanceConfirm,
            Self::TabCreate(_) => CreatePhase::TabCreate,
            Self::TabConfirm => CreatePhase::TabConfirm,
            Self::Attach(_) => CreatePhase::Attach,
            Self::PlacementConfirm => CreatePhase::PlacementConfirm,
            Self::CloseInstance(_) => CreatePhase::CloseInstance,
            Self::Created => CreatePhase::Created,
            Self::Failed(_) => CreatePhase::Failed,
        }
    }

    pub(super) fn terminal(&self) -> bool {
        matches!(self, Self::Created | Self::Failed(_))
    }
}

/// One creation sequence owned by the session.
pub(super) struct CreateEntry {
    pub(super) target: CreateTarget,
    pub(super) step: Step,
    pub(super) instance: Option<InstanceId>,
    pub(super) tab: Option<String>,
    pub(super) placement: Option<String>,
    /// The typed attach rejection being compensated in `CloseInstance`.
    pub(super) attach_error: Option<WorkspaceError>,
}

impl CreateEntry {
    pub(super) fn fail(&mut self, error: CreateError) {
        let stage = self.step.phase();
        self.fail_at(error, stage);
    }

    pub(super) fn fail_at(&mut self, error: CreateError, stage: CreatePhase) {
        self.step = Step::Failed(CreateFailure::new(stage, error));
    }

    pub(super) fn state(&self) -> CreateState {
        let failure = match &self.step {
            Step::Failed(failure) => Some(*failure),
            Step::CloseInstance(_) => self.attach_error.map(|error| {
                CreateFailure::new(CreatePhase::Attach, CreateError::Workspace(error))
            }),
            _ => None,
        };
        CreateState::new(
            self.step.phase(),
            self.instance.clone(),
            self.tab.clone(),
            self.placement.clone(),
            failure,
        )
    }

    /// Wakes the owner when an in-flight call resolves; confirmation steps
    /// wake with the platform replicas they wait on.
    pub(super) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let ready = match &mut self.step {
            Step::InstanceCreate(call) => call.poll_done(cx).is_ready(),
            Step::TabCreate(call) | Step::Attach(call) => call.poll_done(cx).is_ready(),
            Step::CloseInstance(call) => call.poll_done(cx).is_ready(),
            _ => false,
        };
        if ready {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// The sequences of one session, keyed by their deterministic ordinal.
#[derive(Default)]
pub(crate) struct Creates {
    pub(super) entries: BTreeMap<u64, CreateEntry>,
    pub(super) next: u64,
}

impl Creates {
    pub(super) fn active(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| !entry.step.terminal())
            .count()
    }

    /// Drops the oldest terminal entries beyond [`MAX_TERMINAL_CREATES`].
    /// Active entries are never pruned.
    pub(super) fn prune_terminal(&mut self) {
        let terminal = self
            .entries
            .values()
            .filter(|entry| entry.step.terminal())
            .count();
        let Some(excess) = terminal.checked_sub(MAX_TERMINAL_CREATES) else {
            return;
        };
        let stale: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.step.terminal())
            .map(|(id, _)| *id)
            .take(excess)
            .collect();
        for id in stale {
            self.entries.remove(&id);
        }
    }
}
