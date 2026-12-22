//! Device-local destructive confirmation descriptions of
//! `docs/specs/ui/07-projects-actions.md`.
//!
//! All copy here is interim until the spec finalizes exact confirmation copy.

use lattice_deck_model::{DestructiveConfirmDialogFrame, DestructiveTarget};

use crate::describe::add_worker::DialogStatus;
use crate::describe::glyph::{failed_glyph, waiting_glyph};

/// Renderable copy for one open destructive confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DestructiveConfirmDesc {
    /// Dialog header title.
    pub(crate) title: &'static str,
    /// Primary warning naming the target item (PSA-12).
    pub(crate) prompt: String,
    /// Secondary reassurance or consequence copy.
    pub(crate) detail: &'static str,
    /// Destructive confirm button label.
    pub(crate) confirm_label: &'static str,
    /// Cancel button label.
    pub(crate) cancel_label: &'static str,
}

/// Describes the open destructive confirmation dialog for `dialog`.
pub(crate) fn describe_destructive_confirm(
    dialog: &DestructiveConfirmDialogFrame,
) -> DestructiveConfirmDesc {
    let label = dialog.target_label();
    let (title, confirm_label, prompt, detail) = match dialog.target() {
        DestructiveTarget::Project { .. } => (
            "Delete project",
            "Delete",
            format!("Delete project \"{label}\"?"),
            "Removes this project from Lattice. Files on disk are not deleted.",
        ),
        DestructiveTarget::Session { .. } => (
            "Kill session",
            "Kill session",
            format!("Kill session \"{label}\"?"),
            "All tabs and running processes in this session will be terminated. This cannot be undone.",
        ),
        DestructiveTarget::Tab { .. } => (
            "Close tab",
            "Close",
            format!("Close tab \"{label}\"?"),
            "Panes in this tab will be terminated. This cannot be undone.",
        ),
        // PSA-19.
        DestructiveTarget::TabKill { .. } => (
            "Force kill tab",
            "Force kill",
            format!("Force kill tab \"{label}\"?"),
            "Programs in this tab stop immediately and cannot save. This cannot be undone.",
        ),
    };
    DestructiveConfirmDesc {
        title,
        prompt,
        detail,
        confirm_label,
        cancel_label: "Cancel",
    }
}

/// Status line of the destructive confirmation dialog, or none while idle
/// (PSA-15, PSA-16).
pub(crate) fn dialog_status(dialog: &DestructiveConfirmDialogFrame) -> Option<DialogStatus> {
    if dialog.pending() {
        let copy = match dialog.target() {
            DestructiveTarget::Project { .. } => "deleting project…",
            DestructiveTarget::Session { .. } => "killing session…",
            DestructiveTarget::Tab { .. } => "closing tab…",
            DestructiveTarget::TabKill { .. } => "killing tab…",
        };
        return Some(DialogStatus {
            glyph: waiting_glyph(),
            copy: copy.to_owned(),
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
    use lattice_deck_model::{ChromeInput, DestructiveConfirmFrame, DestructiveTarget, ShellInput};

    use super::*;
    use crate::fixtures::{FIXTURE_PROJECT, Fixture, worker};

    fn dialog_for(
        target: DestructiveTarget,
        submit: bool,
        error: Option<&'static str>,
    ) -> DestructiveConfirmDialogFrame {
        let mut fixture = Fixture::new(&[(0, Some("running"))]);
        fixture.projects(&[(FIXTURE_PROJECT, "Demo", "/work/demo", 1.0)]);
        fixture
            .model
            .route_input(ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(
                target.clone(),
            )))
            .expect("open destructive confirm");
        if submit {
            fixture
                .model
                .route_input(ShellInput::Chrome(ChromeInput::SubmitDestructiveConfirm))
                .expect("submit destructive confirm");
        }
        if let Some(code) = error {
            fixture
                .model
                .report_destructive_error(&worker(), &target, code);
        }
        match fixture.model.shell_frame().destructive_confirm() {
            DestructiveConfirmFrame::Dialog(dialog) => dialog.clone(),
            DestructiveConfirmFrame::Closed => panic!("expected open destructive dialog"),
        }
    }

    #[test]
    fn destructive_descriptions_cover_targets_and_status() {
        let project = describe_destructive_confirm(&dialog_for(
            DestructiveTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(project.title, "Delete project");
        assert_eq!(project.confirm_label, "Delete");
        assert!(project.prompt.contains("Demo"));
        assert!(project.detail.contains("not deleted"));

        let session = describe_destructive_confirm(&dialog_for(
            DestructiveTarget::Session {
                id: "session-1".to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(session.title, "Kill session");
        assert_eq!(session.confirm_label, "Kill session");
        assert!(session.prompt.contains("Session"));

        let tab = describe_destructive_confirm(&dialog_for(
            DestructiveTarget::Tab {
                id: "tab-1".to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(tab.title, "Close tab");
        assert_eq!(tab.confirm_label, "Close");
        assert!(tab.prompt.contains("Demo"));

        // PSA-19: the force-kill copy is exact.
        let kill = describe_destructive_confirm(&dialog_for(
            DestructiveTarget::TabKill {
                id: "tab-1".to_owned(),
            },
            false,
            None,
        ));
        assert_eq!(kill.title, "Force kill tab");
        assert_eq!(kill.prompt, "Force kill tab \"Demo\"?");
        assert_eq!(
            kill.detail,
            "Programs in this tab stop immediately and cannot save. This cannot be undone."
        );
        assert_eq!(kill.confirm_label, "Force kill");

        let err = dialog_status(&dialog_for(
            DestructiveTarget::Project {
                id: FIXTURE_PROJECT.to_owned(),
            },
            true,
            Some("project.has_sessions"),
        ))
        .expect("error status");
        assert!(err.failed);
        assert_eq!(err.copy, "failed · project.has_sessions");
    }
}
