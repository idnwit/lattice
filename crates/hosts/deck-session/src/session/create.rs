//! The R6 app creation sequencer of AP-7, AP-11, and AP-12 of
//! `docs/specs/ui/08-app-picker.md`, headless: no picker model, no
//! rendering.
//!
//! Choosing a picker entry starts one create-then-attach sequence:
//! `instance.create` first, then — only for a new-tab target —
//! `workspace.tab.create`, then `workspace.placement.attach`. Every next
//! request waits for the previous effect in the session-owned confirmed
//! replicas (AP-12): the instance record in `/instances`, the tab and the
//! placement in `/workspace`. RPC answers alone never advance a sequence
//! past confirmation, and nothing here ever mutates the deck model.
//!
//! Response-loss correlation is an unresolved protocol question (WSR-19
//! to WSR-21 say a lost response never rolls back an applied action, but
//! the caller cannot correlate). R6 therefore implements conservative
//! semantics: a sequence never retries and never guesses object ids after
//! `Malformed`, `Transport`, or a closed receiver. Such outcomes fail the
//! sequence as [`CreateError::Unknown`] at the current stage; when the
//! instance id is already known it stays preserved in the failure state.
//! Answers carrying an id outside its workspace bounds fail the same way.
//!
//! AP-11 says the deck closes the instance when attachment fails; whether
//! that covers unknown outcomes is ambiguous and the owner has been asked.
//! Until confirmed, this sequencer implements only the safe interpretation:
//! it auto-closes after a definitive typed `Rejected` attach outcome, and
//! never auto-closes after `Malformed`/`Transport`, because the placement
//! may have been applied and closing would destroy user-visible state.
//! While that close is in flight, the snapshot exposes the typed attach
//! failure next to the `CloseInstance` phase instead of hiding it.
//!
//! A rebind fails every active sequence as transport-class
//! ([`CreateError::Unknown`]); a sequence compensating a typed attach
//! rejection keeps that typed failure instead. Sequences never resume or
//! infer across connections. Active sequences are bounded by
//! [`MAX_ACTIVE_CREATES`]; terminal entries are retained up to
//! [`MAX_TERMINAL_CREATES`]; ids are deterministic ordinals of the session.

mod drive;
mod machine;

use lattice_wasm_runtime::is_valid_app_id;
use lattice_workspace::{
    IDIR_MAX_APP_BYTES, InstanceError, InstanceId, WSPC_MAX_ID_BYTES, WSPC_MAX_TITLE_BYTES,
    WorkspaceError, is_valid_id_encoding,
};

pub(crate) use machine::Creates;

/// Maximum concurrently active creation sequences of one session.
///
/// A small explicit bound: the R6 picker offers at most the test-only
/// sample app, so parallel creates beyond this bound are refused at start
/// rather than queued without bound.
pub const MAX_ACTIVE_CREATES: usize = 4;

/// Maximum terminal creation entries retained per session.
///
/// Once this many terminal entries exist, the oldest terminal entries are
/// pruned; active entries are never pruned. `forget_create` drops a
/// retained terminal entry before the cap is reached.
pub const MAX_TERMINAL_CREATES: usize = 16;

/// Whether `id` is a valid worker-allocated workspace record id: nonempty
/// and within `WSPC_MAX_ID_BYTES` (WSPC-6).
pub(super) fn valid_workspace_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= WSPC_MAX_ID_BYTES
}

/// Deterministic ordinal of one creation sequence within its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CreateId(u64);

impl CreateId {
    /// The session-local ordinal, increasing from zero.
    pub const fn ordinal(self) -> u64 {
        self.0
    }
}

/// Where the new pane-mode instance is placed (AP-12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateTarget {
    kind: CreateTargetKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CreateTargetKind {
    ExistingTab { tab: String },
    NewTab { session: String, title: String },
}

impl CreateTarget {
    /// Builds an existing-tab target, or `None` when `tab` is empty or
    /// exceeds `WSPC_MAX_ID_BYTES`.
    pub fn existing_tab(tab: impl Into<String>) -> Option<Self> {
        let tab = tab.into();
        valid_workspace_id(&tab).then_some(Self {
            kind: CreateTargetKind::ExistingTab { tab },
        })
    }

    /// Builds a new-tab target in `session`, or `None` when `session` is
    /// empty or exceeds `WSPC_MAX_ID_BYTES`, or `title` exceeds
    /// `WSPC_MAX_TITLE_BYTES`.
    pub fn new_tab(session: impl Into<String>, title: impl Into<String>) -> Option<Self> {
        let session = session.into();
        let title = title.into();
        (valid_workspace_id(&session) && title.len() <= WSPC_MAX_TITLE_BYTES).then_some(Self {
            kind: CreateTargetKind::NewTab { session, title },
        })
    }

    /// Target tab id of an existing-tab target.
    pub fn tab(&self) -> Option<&str> {
        match &self.kind {
            CreateTargetKind::ExistingTab { tab } => Some(tab),
            CreateTargetKind::NewTab { .. } => None,
        }
    }

    /// Target session id of a new-tab target.
    pub fn session(&self) -> Option<&str> {
        match &self.kind {
            CreateTargetKind::ExistingTab { .. } => None,
            CreateTargetKind::NewTab { session, .. } => Some(session),
        }
    }

    /// Tab title of a new-tab target.
    pub fn title(&self) -> Option<&str> {
        match &self.kind {
            CreateTargetKind::ExistingTab { .. } => None,
            CreateTargetKind::NewTab { title, .. } => Some(title),
        }
    }
}

/// One picker creation request: the application and the project the new
/// instance binds (AP-10), with its placement target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateRequest {
    app: String,
    project: String,
    target: CreateTarget,
}

impl CreateRequest {
    /// Builds a creation request, or `None` when `app` violates MF-3 or
    /// `IDIR_MAX_APP_BYTES`, or `project` violates ID-25.
    pub fn new(
        app: impl Into<String>,
        project: impl Into<String>,
        target: CreateTarget,
    ) -> Option<Self> {
        let app = app.into();
        let project = project.into();
        (is_valid_app_id(&app) && app.len() <= IDIR_MAX_APP_BYTES && is_valid_id_encoding(&project))
            .then_some(Self {
                app,
                project,
                target,
            })
    }

    /// Application id (IR-4).
    pub fn app(&self) -> &str {
        &self.app
    }

    /// Project id the new instance binds (IR-6); a pane-mode instance's
    /// project must match the target session's project (WSPC-39).
    pub fn project(&self) -> &str {
        &self.project
    }

    /// Placement target of the new instance.
    pub fn target(&self) -> &CreateTarget {
        &self.target
    }
}

/// Phase of one creation sequence, also used as the failure stage.
///
/// The order is the sequence order: instance creation, its confirmed
/// record, tab creation and confirmation for new-tab targets, attachment,
/// its confirmed placement, then either `Created` or — only after a typed
/// attach rejection — the AP-11 close of the created instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatePhase {
    /// `instance.create` in flight.
    InstanceCreate,
    /// Waiting for the confirmed `/instances` record.
    InstanceConfirm,
    /// `workspace.tab.create` in flight (new-tab targets only).
    TabCreate,
    /// Waiting for the confirmed `/workspace` tab.
    TabConfirm,
    /// `workspace.placement.attach` in flight.
    Attach,
    /// Waiting for the confirmed `/workspace` placement.
    PlacementConfirm,
    /// `instance.close` in flight after a typed attach rejection (AP-11).
    CloseInstance,
    /// The placement is confirmed; the sequence succeeded.
    Created,
    /// The sequence failed; see [`CreateState::failure`].
    Failed,
}

/// Stable typed error class of a failed creation sequence (AP-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateError {
    /// `instance.create` answered with its typed application error.
    Instance(InstanceError),
    /// `workspace.tab.create` or `workspace.placement.attach` answered
    /// with its typed application error.
    Workspace(WorkspaceError),
    /// The outcome is unknown: transport failure, malformed answer, closed
    /// receiver, connection loss, or a returned id outside its bounds or
    /// encoding. The action may have been applied; the sequence never
    /// retries and never guesses object ids. When the instance id was
    /// already known it remains in [`CreateState::instance`].
    Unknown,
}

/// The terminal failure of one sequence: the phase it failed in and its
/// stable typed error class. While `CloseInstance` compensates a typed
/// attach rejection, the snapshot exposes that failure at `Attach`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateFailure {
    stage: CreatePhase,
    error: CreateError,
}

impl CreateFailure {
    pub(super) const fn new(stage: CreatePhase, error: CreateError) -> Self {
        Self { stage, error }
    }

    /// Phase the failure became final in.
    pub const fn stage(&self) -> CreatePhase {
        self.stage
    }

    /// Stable typed error class.
    pub const fn error(&self) -> CreateError {
        self.error
    }
}

/// Inspection snapshot of one creation sequence for the picker surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateState {
    phase: CreatePhase,
    instance: Option<InstanceId>,
    tab: Option<String>,
    placement: Option<String>,
    failure: Option<CreateFailure>,
}

impl CreateState {
    pub(super) fn new(
        phase: CreatePhase,
        instance: Option<InstanceId>,
        tab: Option<String>,
        placement: Option<String>,
        failure: Option<CreateFailure>,
    ) -> Self {
        Self {
            phase,
            instance,
            tab,
            placement,
            failure,
        }
    }

    /// Current phase.
    pub const fn phase(&self) -> CreatePhase {
        self.phase
    }

    /// The created instance id once known — including inside failures, so
    /// an unknown-outcome failure never loses track of a live object.
    pub const fn instance(&self) -> Option<&InstanceId> {
        self.instance.as_ref()
    }

    /// The target tab id once fixed: immediately for existing-tab targets,
    /// after `workspace.tab.create` answers for new-tab targets.
    pub fn tab(&self) -> Option<&str> {
        self.tab.as_deref()
    }

    /// The confirmed-or-answered placement id once known.
    pub fn placement(&self) -> Option<&str> {
        self.placement.as_deref()
    }

    /// The failure once known: terminal in [`CreatePhase::Failed`], and the
    /// typed attach rejection while [`CreatePhase::CloseInstance`]
    /// compensates it.
    pub const fn failure(&self) -> Option<CreateFailure> {
        self.failure
    }
}

/// Refusal to start a creation sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CreateStartError {
    /// [`MAX_ACTIVE_CREATES`] sequences are already active; the start is
    /// refused rather than queued without bound. Terminal entries do not
    /// count, but should be dropped with `forget_create` once observed.
    #[error("too many active creation sequences")]
    Busy,
}

impl CreateStartError {
    /// Stable machine-readable code for logs and failure reporting.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Busy => "deck.create_busy",
        }
    }
}
