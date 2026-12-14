//! App-picker descriptions of `docs/specs/ui/08-app-picker.md`.
//!
//! All copy here is interim: 08-app-picker.md leaves the picker title, entry
//! content, and empty-state copy undecided.

use lattice_deck_model::AppPickerDialogFrame;

use crate::describe::add_worker::DialogStatus;
use crate::describe::glyph::{failed_glyph, waiting_glyph};

/// Interim dialog title (08-app-picker.md TBD on title copy).
pub(crate) const TITLE: &str = "Open app";
/// Interim AP-4 empty-state title.
///
/// TBD: what is the empty-picker copy? This title is interim.
pub(crate) const EMPTY_TITLE: &str = "No apps available";
/// Interim AP-4 empty-state detail.
///
/// TBD: what is the empty-picker copy? This detail is interim.
pub(crate) const EMPTY_DETAIL: &str = "This deck has no pane apps to open";
/// Interim waiting copy.
///
/// TBD: exact pending copy is open in 08-app-picker.md.
pub(crate) const CREATING_COPY: &str = "opening app…";
/// Interim footer hint (08-app-picker.md TBD on exact copy).
pub(crate) const HINT: &str = "Enter opens · Esc closes";
/// Interim mode meta of one entry; every picker entry is a pane-mode app
/// (AP-1).
pub(crate) const ENTRY_MODE: &str = "pane";
/// Accessible disabled reason of an entry while a creation is pending.
pub(crate) const ENTRY_DISABLED_REASON: &str = "disabled · opening app…";

/// Renderable metadata of one picker entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EntryDesc {
    /// Application id, for selectors and submit routing.
    pub(crate) app: String,
    /// Entry display name.
    pub(crate) name: String,
    /// Id and mode metadata line.
    pub(crate) meta: String,
}

/// Describes the entries of an open picker dialog.
///
/// TBD: what does one picker entry show — name, description, mode, or icon?
/// The name, id, and `pane` mode meta are interim.
pub(crate) fn entries(dialog: &AppPickerDialogFrame) -> Vec<EntryDesc> {
    dialog
        .entries()
        .iter()
        .map(|entry| EntryDesc {
            app: entry.app().to_owned(),
            name: entry.name().to_owned(),
            meta: format!("{} · {ENTRY_MODE}", entry.app()),
        })
        .collect()
}

/// Status line of the picker dialog, or none while idle.
///
/// TBD: exact failure presentation and copy are open in 08-app-picker.md; the
/// inline failure uses the patterns.md `failed · <code>` form and the error
/// code stays the opaque host-supplied class.
pub(crate) fn dialog_status(dialog: &AppPickerDialogFrame) -> Option<DialogStatus> {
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
#[path = "app_picker_tests.rs"]
mod tests;
