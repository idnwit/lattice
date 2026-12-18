//! Device-local rename prompt descriptions of `docs/specs/ui/07-projects-actions.md`.
//!
//! All copy here is interim until the spec finalizes exact prompt copy.

use lattice_deck_model::{RenameDialogFrame, RenameTarget};

use crate::describe::add_worker::DialogStatus;
use crate::describe::glyph::{failed_glyph, waiting_glyph};

/// Interim waiting copy while a rename RPC is in flight.
pub(crate) const RENAMING_COPY: &str = "renaming…";

/// Renderable copy for one open rename prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RenameDesc {
    /// Dialog header title.
    pub(crate) title: &'static str,
    /// Single-line input label.
    pub(crate) field_label: &'static str,
    /// Placeholder shown when the draft is cleared.
    pub(crate) placeholder: &'static str,
    /// Footer keyboard hint.
    pub(crate) hint: &'static str,
    /// Primary submit button label.
    pub(crate) submit_label: &'static str,
    /// Cancel button label.
    pub(crate) cancel_label: &'static str,
}

/// Describes the open rename prompt for `dialog`.
pub(crate) fn describe_rename(dialog: &RenameDialogFrame) -> RenameDesc {
    let (title, field_label, placeholder) = match dialog.target() {
        RenameTarget::Project { .. } => ("Rename project", "Name", "project name"),
        RenameTarget::Session { .. } => ("Rename session", "Title", "session title"),
        RenameTarget::Tab { .. } => ("Rename tab", "Title", "tab title"),
    };
    RenameDesc {
        title,
        field_label,
        placeholder,
        hint: "Enter renames · Esc closes",
        submit_label: "Rename",
        cancel_label: "Cancel",
    }
}

/// Status line of the rename prompt, or none while idle (PSA-9, PSA-11).
pub(crate) fn dialog_status(dialog: &RenameDialogFrame) -> Option<DialogStatus> {
    if dialog.pending() {
        return Some(DialogStatus {
            glyph: waiting_glyph(),
            copy: RENAMING_COPY.to_owned(),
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
mod tests {
    use lattice_deck_model::{ChromeInput, RenameFrame, RenameTarget, ShellInput};

    use super::*;
    use crate::fixtures::{FIXTURE_PROJECT, Fixture, worker};

    fn dialog_for(
        target: RenameTarget,
        submit: bool,
        error: Option<&'static str>,
    ) -> RenameDialogFrame {
        let mut fixture = Fixture::new(&[(0, Some("running"))]);
        fixture.projects(&[(FIXTURE_PROJECT, "Demo", "/work/demo", 1.0)]);
        fixture
            .model
            .route_input(ShellInput::Chrome(ChromeInput::OpenRename(target.clone())))
            .expect("open rename");
        if submit {
            fixture
                .model
                .route_input(ShellInput::Chrome(ChromeInput::SubmitRename {
                    name: "Next".to_owned(),
                }))
                .expect("submit rename");
        }
        if let Some(code) = error {
            fixture.model.report_rename_error(&worker(), &target, code);
        }
        match fixture.model.shell_frame().rename() {
            RenameFrame::Dialog(dialog) => dialog.clone(),
            RenameFrame::Closed => panic!("expected open rename dialog"),
        }
    }

    #[test]
    fn rename_descriptions_and_status_cover_all_targets() {
        let project = describe_rename(&dialog_for(
            RenameTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(project.title, "Rename project");
        assert_eq!(project.field_label, "Name");

        let session = describe_rename(&dialog_for(
            RenameTarget::Session {
                id: "session-1".to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(session.title, "Rename session");
        assert_eq!(session.field_label, "Title");

        let tab = describe_rename(&dialog_for(
            RenameTarget::Tab {
                id: "tab-1".to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(tab.title, "Rename tab");
        assert_eq!(tab.field_label, "Title");

        let pending = dialog_status(&dialog_for(
            RenameTarget::Tab {
                id: "tab-1".to_owned(),
            },
            true,
            None,
        ))
        .expect("pending status");
        assert!(!pending.failed);
        assert_eq!(pending.copy, RENAMING_COPY);

        let error = dialog_status(&dialog_for(
            RenameTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
            true,
            Some("project.duplicate_name"),
        ))
        .expect("error status");
        assert!(error.failed);
        assert_eq!(error.copy, "failed · project.duplicate_name");
    }
}
