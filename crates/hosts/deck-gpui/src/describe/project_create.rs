//! Create-project dialog descriptions of `docs/specs/ui/07-projects.md`.
//!
//! All copy here is interim: 07-projects.md leaves the exact dialog copy,
//! field labels, submit label, and failure presentation undecided.

use lattice_deck_model::ProjectCreateDialogFrame;

use crate::describe::add_worker::DialogStatus;
use crate::describe::glyph::{failed_glyph, waiting_glyph};

/// Interim dialog title (07-projects.md TBD on exact dialog copy).
pub(crate) const TITLE: &str = "Create project";
/// Interim name field label (PS-8).
pub(crate) const NAME_LABEL: &str = "Name";
/// Interim folder field label (PS-8).
pub(crate) const FOLDER_LABEL: &str = "Folder on worker";
/// Interim name field placeholder.
pub(crate) const NAME_PLACEHOLDER: &str = "project name";
/// Interim folder field placeholder.
pub(crate) const FOLDER_PLACEHOLDER: &str = "/path/on/worker";
/// Interim submit button label; labels are verbs.
pub(crate) const SUBMIT_LABEL: &str = "Create";
/// Interim footer hint (07-projects.md TBD on exact dialog copy).
pub(crate) const HINT: &str = "Enter creates · Esc closes";
/// Interim waiting copy.
pub(crate) const CREATING_COPY: &str = "creating project…";
/// Stable code of PJR-9 rows 2 and 3, shown while a draft is over bounds.
pub(crate) const BOUNDS_CODE: &str = "project.bounds_exceeded";
/// Interim disabled-reason copy for an over-bound draft.
pub(crate) const BOUNDS_REASON: &str = "fields over bounds";

/// Lead line naming the worker the project is created on (PS-9).
pub(crate) fn lead_copy(worker_title: &str) -> String {
    format!("Create a project on {worker_title}")
}

/// Interim inline failure for a draft over the project-create bounds.
///
/// TBD: how over-bound fields are presented is open in 07-projects.md; the
/// worker-equivalent `project.bounds_exceeded` code is shown inline.
pub(crate) fn bounds_status() -> DialogStatus {
    DialogStatus {
        glyph: failed_glyph(),
        copy: format!("failed · {BOUNDS_CODE}"),
        failed: true,
    }
}

/// Status line of the create-project dialog, or none while idle.
///
/// TBD: exact validation/failure copy is open in 07-projects.md; the inline
/// failure uses the patterns.md `failed · <code>` form and the error code
/// stays the opaque host-supplied class.
pub(crate) fn dialog_status(dialog: &ProjectCreateDialogFrame) -> Option<DialogStatus> {
    if dialog.pending() {
        return Some(DialogStatus {
            glyph: waiting_glyph(),
            copy: CREATING_COPY.to_owned(),
            failed: false,
        });
    }
    dialog.error().map(|code| DialogStatus {
        glyph: failed_glyph(),
        copy: format!("failed · {code}"),
        failed: true,
    })
}

#[cfg(test)]
#[path = "project_create_tests.rs"]
mod tests;
