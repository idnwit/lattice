//! Add-worker surface descriptions of `docs/specs/ui/09-add-worker.md`.
//!
//! Every copy and token choice here follows patterns.md, components.md, and
//! the FB-6 connection-state mapping of 03-feedback.md.

use gpui::Rgba;
use lattice_deck_model::{AddWorkerDialogFrame, AddWorkerResultFrame, LinkState, WorkerRailEntry};

use crate::describe::glyph::{Glyph, failed_glyph, link_glyph, waiting_glyph};
use crate::tokens::{color, state};

/// Waiting status copy of the add-worker dialog (patterns.md › Add worker).
pub(crate) const PAIRING_COPY: &str = "pairing with worker…";

/// One status line of the paste dialog: waiting or validation/config error.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DialogStatus {
    /// State glyph: waiting bar or error square.
    pub(crate) glyph: Glyph,
    /// Status copy.
    pub(crate) copy: String,
    /// Whether this is an inline failure, drawn in `state/error`.
    pub(crate) failed: bool,
}

/// Status line of the paste dialog, or none while idle (patterns.md).
///
/// TBD: exact validation-error presentation and copy are open in
/// 09-add-worker.md; `failed · <code>` is the patterns.md inline-failure form
/// and the error code stays the opaque host-supplied class.
pub(crate) fn dialog_status(dialog: &AddWorkerDialogFrame) -> Option<DialogStatus> {
    if dialog.pending() {
        return Some(DialogStatus {
            glyph: waiting_glyph(),
            copy: PAIRING_COPY.to_owned(),
            failed: false,
        });
    }
    dialog.error().map(|code| DialogStatus {
        glyph: failed_glyph(),
        copy: format!("failed · {code}"),
        failed: true,
    })
}

/// Connection presentation of the result surface (AW-10, AW-11, FB-6).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResultStatus {
    /// FB-6 shape and hue for the live link state.
    pub(crate) glyph: Glyph,
    /// `paired · <title>` followed by the FB status copy.
    pub(crate) copy: String,
    /// FB connection label, exposed for the rendered status selector.
    pub(crate) label: &'static str,
}

/// Renderable result surface data (AW-10, AW-12).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResultDesc {
    /// Deck payload presentation text (AW-12, AW-14).
    pub(crate) payload: String,
    /// Live status line carrying the pinned worker title.
    pub(crate) status: ResultStatus,
}

/// Describes the result surface against the current worker-rail links.
///
/// TBD: exact result copy is open in 09-add-worker.md. `paired · <name>` is
/// the patterns.md interim copy, and the rest is the FB status-bar copy of
/// 03-feedback.md. When the pinned worker is not yet in the rail, AW-10's
/// connecting presentation applies until the host rail frame carries it.
pub(crate) fn describe_result(
    result: &AddWorkerResultFrame,
    workers: &[WorkerRailEntry],
) -> ResultDesc {
    let fallback = LinkState::Connecting;
    let link = workers
        .iter()
        .find(|entry| entry.id() == result.worker())
        .map(WorkerRailEntry::link)
        .unwrap_or(&fallback);
    ResultDesc {
        payload: result.deck_payload().to_owned(),
        status: ResultStatus {
            glyph: link_glyph(link.mark()),
            copy: format!("paired · {}", link.status_copy(result.worker_title())),
            label: link.label(),
        },
    }
}

/// Border color of the paste field (components.md › Input).
///
/// Error wins over focus and hover; focus is `accent`; otherwise
/// `line/strong`. Hover uses [`paste_field_hover_border`] when unfocused and
/// error-free.
pub(crate) fn paste_field_border(has_error: bool, focused: bool) -> Rgba {
    if has_error {
        state::ERROR
    } else if focused {
        color::ACCENT
    } else {
        color::LINE_STRONG
    }
}

/// Hover border of the paste field (components.md › Input).
pub(crate) fn paste_field_hover_border() -> Rgba {
    color::FG_DIM
}

#[cfg(test)]
#[path = "add_worker_tests.rs"]
mod tests;
