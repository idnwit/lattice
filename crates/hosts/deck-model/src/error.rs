use lattice_view_tree::ViewTreeError;
use thiserror::Error;

/// Snapshot ingestion error of the deck model.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DeckModelError {
    /// A `/workspace` snapshot failed schema-version-1 validation or extraction.
    #[error("invalid workspace snapshot")]
    InvalidWorkspaceSnapshot,
    /// An `/instances` snapshot failed schema-version-1 validation or extraction.
    #[error("invalid instance-directory snapshot")]
    InvalidDirectorySnapshot,
    /// A `/projects` snapshot failed schema-version-1 validation or extraction.
    #[error("invalid projects snapshot")]
    InvalidProjectsSnapshot,
    /// The named worker is unknown.
    #[error("unknown worker")]
    UnknownWorker,
    /// The instance is absent from the worker's directory snapshot.
    #[error("unknown instance")]
    UnknownInstance,
    /// The accepted tree could not be reconciled; the prior baseline is kept.
    #[error("view tree reconciliation failed: {0:?}")]
    ReconcileFailed(ViewTreeError),
}

impl DeckModelError {
    /// Stable machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidWorkspaceSnapshot => "deck.invalid_workspace_snapshot",
            Self::InvalidDirectorySnapshot => "deck.invalid_directory_snapshot",
            Self::InvalidProjectsSnapshot => "deck.invalid_projects_snapshot",
            Self::UnknownWorker => "deck.unknown_worker",
            Self::UnknownInstance => "deck.unknown_instance",
            Self::ReconcileFailed(_) => "deck.reconcile_failed",
        }
    }
}

/// Input rejected before it could become chrome behavior or canonical event bytes.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DeckInputError {
    /// The target worker, instance, surface, or key is not currently renderable.
    #[error("input target is absent")]
    AbsentTarget,
    /// The widget is disabled, so IE-40 forbids producing the event.
    #[error("input target is disabled")]
    Disabled,
    /// The event kind does not match the target widget or vocabulary-v0 delivery subset.
    #[error("input event is unsupported for target")]
    UnsupportedEvent,
    /// The target is inside a missing, incompatible, malformed, or input-blocked tree.
    #[error("viewer has no accepted tree")]
    NoAcceptedTree,
    /// The worker link is not in a normally connected state, so no viewer
    /// input may flow.
    #[error("worker link is unusable")]
    LinkUnusable,
    /// The target instance has no live (`running` or `degraded`) directory
    /// record, so no viewer input may reach it.
    #[error("instance is not live")]
    InstanceNotLive,
    /// Canonical event encoding exceeded the input-event bound.
    #[error("input event is invalid: {0:?}")]
    InvalidEvent(lattice_input_events::InputEventError),
    /// The chrome input names an unknown object.
    #[error("unknown chrome target")]
    UnknownChromeTarget,
    /// The chrome surface already has an in-flight action and refuses more input.
    #[error("chrome surface is busy")]
    Busy,
    /// A view tree error observed while revalidating an input target.
    #[error("view tree target invalid: {0:?}")]
    Tree(ViewTreeError),
}

impl DeckInputError {
    /// Stable machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::AbsentTarget => "deck.input_absent_target",
            Self::Disabled => "deck.input_disabled",
            Self::UnsupportedEvent => "deck.input_unsupported_event",
            Self::NoAcceptedTree => "deck.input_no_accepted_tree",
            Self::LinkUnusable => "deck.input_link_unusable",
            Self::InstanceNotLive => "deck.input_instance_not_live",
            Self::InvalidEvent(_) => "deck.input_invalid_event",
            Self::UnknownChromeTarget => "deck.input_unknown_chrome_target",
            Self::Busy => "deck.input_busy",
            Self::Tree(_) => "deck.input_invalid_tree",
        }
    }
}
