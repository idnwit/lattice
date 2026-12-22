//! Key of one in-flight session or tab action, and where its outcome is
//! reported (`docs/specs/ui/07-projects-actions.md` › Error mapping).

use lattice_deck_model::{DestructiveTarget, RenameTarget, WorkerId};
use lattice_reliable_contract::ReliableConn;
use lattice_workspace::WorkspaceError;

use super::DeckHost;
use super::sessions::{
    OFFLINE_CODE, OUTCOME_UNKNOWN_CODE, TAB_OFFLINE_CODE, TAB_OUTCOME_UNKNOWN_CODE,
    session_action_error_code, tab_action_error_code,
};

/// Key of one in-flight session or tab rename, kill, or close call.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum WorkspaceActionKey {
    SessionRename(String),
    SessionKill(String),
    TabRename(String),
    TabClose(String),
    TabKill(String),
}

impl WorkspaceActionKey {
    pub(super) const fn offline_code(&self) -> &'static str {
        match self {
            Self::SessionRename(_) | Self::SessionKill(_) => OFFLINE_CODE,
            Self::TabRename(_) | Self::TabClose(_) | Self::TabKill(_) => TAB_OFFLINE_CODE,
        }
    }

    pub(super) const fn unknown_code(&self) -> &'static str {
        match self {
            Self::SessionRename(_) | Self::SessionKill(_) => OUTCOME_UNKNOWN_CODE,
            Self::TabRename(_) | Self::TabClose(_) | Self::TabKill(_) => TAB_OUTCOME_UNKNOWN_CODE,
        }
    }

    pub(super) fn error_code(&self, error: WorkspaceError) -> &'static str {
        match self {
            Self::SessionRename(_) | Self::SessionKill(_) => session_action_error_code(error),
            Self::TabRename(_) | Self::TabClose(_) | Self::TabKill(_) => {
                tab_action_error_code(error)
            }
        }
    }

    pub(super) fn report_error<C: ReliableConn>(
        &self,
        host: &mut DeckHost<C>,
        worker: &WorkerId,
        code: &'static str,
    ) {
        match self {
            Self::SessionRename(id) => {
                host.model.report_rename_error(
                    worker,
                    &RenameTarget::Session { id: id.clone() },
                    code,
                );
            }
            Self::TabRename(id) => {
                host.model
                    .report_rename_error(worker, &RenameTarget::Tab { id: id.clone() }, code);
            }
            Self::SessionKill(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::Session { id: id.clone() },
                    code,
                );
            }
            Self::TabClose(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::Tab { id: id.clone() },
                    code,
                );
            }
            Self::TabKill(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::TabKill { id: id.clone() },
                    code,
                );
            }
        }
    }

    pub(super) fn report_ok<C: ReliableConn>(&self, host: &mut DeckHost<C>, worker: &WorkerId) {
        match self {
            Self::SessionRename(id) => {
                host.model
                    .report_rename_succeeded(worker, &RenameTarget::Session { id: id.clone() });
            }
            Self::TabRename(id) => {
                host.model
                    .report_rename_succeeded(worker, &RenameTarget::Tab { id: id.clone() });
            }
            Self::SessionKill(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::Session { id: id.clone() },
                );
            }
            Self::TabClose(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::Tab { id: id.clone() },
                );
            }
            Self::TabKill(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::TabKill { id: id.clone() },
                );
            }
        }
    }
}
