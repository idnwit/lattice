//! Refusals of tree actions (02-sync.md › Shared UI state, rule 12).

use lattice_app::InstanceId;

/// Why the worker refused a tree action. A refused action changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UiError {
    /// No workspace with that id.
    #[error("no such workspace")]
    WorkspaceNotFound,
    /// No session with that id.
    #[error("no such session")]
    SessionNotFound,
    /// No tab with that id.
    #[error("no such tab")]
    TabNotFound,
    /// A slot names an instance the worker does not run.
    #[error("no instance {0} on this worker")]
    InstanceNotFound(InstanceId),
    /// A layout breaks the 07-layouts model.
    #[error("invalid layout")]
    InvalidLayout,
    /// A name is empty.
    #[error("invalid name")]
    InvalidName,
    /// A workspace folder is empty.
    #[error("invalid folder")]
    InvalidFolder,
    /// A move target index is past the end of its list.
    #[error("index out of range")]
    BadIndex,
    /// A workspace with sessions or a session with tabs cannot be deleted (rule 13).
    #[error("not empty")]
    NotEmpty,
}

impl UiError {
    /// Stable code for the wire and logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::WorkspaceNotFound => "workspace.not_found",
            Self::SessionNotFound => "session.not_found",
            Self::TabNotFound => "tab.not_found",
            Self::InstanceNotFound(_) => "proc.not_found",
            Self::InvalidLayout => "layout.invalid",
            Self::InvalidName => "ui.invalid_name",
            Self::InvalidFolder => "ui.invalid_folder",
            Self::BadIndex => "ui.bad_index",
            Self::NotEmpty => "ui.not_empty",
        }
    }
}
