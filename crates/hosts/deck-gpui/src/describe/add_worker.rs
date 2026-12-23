//! Add-worker surface descriptions of `docs/specs/ui/09-add-worker.md`.
//!
//! Every copy and token choice here follows the approved design page
//! `add-worker-states.html`, patterns.md, and components.md.

use std::time::Duration;

use gpui::Rgba;

use crate::describe::glyph::Glyph;
use crate::tokens::{color, state};

/// The command step 1 shows and copies (AW-5).
pub(crate) const PAIR_COMMAND: &str = "lattice pair";
/// Step 1 lead copy (patterns.md › Add worker).
pub(crate) const STEP_RUN: &str = "1 · Run this on the worker. It prints the pair info and waits.";
/// Step 2 lead copy (patterns.md › Add worker).
pub(crate) const STEP_PASTE: &str = "2 · Paste the pair info here.";
/// Idle chord hint.
pub(crate) const HINT: &str = "Enter connects · Esc closes";

/// One status line of a dialog: waiting or validation/config error.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DialogStatus {
    /// State glyph: waiting bar or error square.
    pub(crate) glyph: Glyph,
    /// Status copy.
    pub(crate) copy: String,
    /// Whether this is an inline failure, drawn in `state/error`.
    pub(crate) failed: bool,
}

/// Whole seconds left of an attempt, rounded up (AW-10).
pub(crate) fn seconds_left(left: Duration) -> u64 {
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

/// Connecting copy; the seconds appear once the deadline is known (AW-10).
pub(crate) fn connecting_copy(left: Option<Duration>) -> String {
    match left {
        Some(left) => format!("connecting · {} s left", seconds_left(left)),
        None => "connecting".to_owned(),
    }
}

/// Failure copy: `failed · <code>` (AW-16).
pub(crate) fn failed_copy(code: &str) -> String {
    format!("failed · {code}")
}

/// Advice under a failure, for the classes that have one (AW-17).
pub(crate) fn failed_advice(code: &str) -> Option<&'static str> {
    (code == "pair.timeout").then_some("Check that lattice pair still waits on the worker.")
}

/// Success notice copy before the worker's name (AW-13).
pub(crate) const PAIRED_PREFIX: &str = "paired · ";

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
