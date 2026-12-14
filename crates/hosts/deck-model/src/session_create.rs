//! Per-project session-create projection of `docs/specs/ui/07-projects.md`
//! (PS-13..PS-15, PS-37..PS-49).
//!
//! The model stores only device-local presentation facts: whether one
//! `workspace.session.create` call is in flight for a project, and the
//! host-supplied opaque stable error code of the last failure. It never
//! creates a session row optimistically and never emits copy.

/// Device-local session-create state of one project row.
///
/// The failure code stays private behind [`Self::code`], matching the
/// opaque error slot of `ProjectCreateDialogFrame`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionCreateFrame {
    phase: Phase,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Pending,
    Failed(&'static str),
}

impl SessionCreateFrame {
    /// A `workspace.session.create` call waits for its outcome (PS-41).
    pub(crate) const fn pending_state() -> Self {
        Self {
            phase: Phase::Pending,
        }
    }

    /// The last submission failed with this host-supplied stable code.
    pub(crate) const fn failed(code: &'static str) -> Self {
        Self {
            phase: Phase::Failed(code),
        }
    }

    /// Whether a submission is in flight and duplicates are refused.
    pub const fn pending(&self) -> bool {
        matches!(self.phase, Phase::Pending)
    }

    /// Host-supplied stable error code of the last failure, if any.
    pub const fn code(&self) -> Option<&'static str> {
        match self.phase {
            Phase::Failed(code) => Some(code),
            Phase::Idle | Phase::Pending => None,
        }
    }
}
