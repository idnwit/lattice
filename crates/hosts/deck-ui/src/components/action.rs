//! Inline action result (patterns.md › Inline action result): one line beside the
//! control that started the action. No toast.

use std::time::Duration;

use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use super::glyph::{Status, state_glyph};
use crate::style::{hrow, meta};
use crate::tokens::{color, space, state};

/// How long a done result stays before the control's label reverts (patterns.md).
pub(crate) const DONE_HOLD: Duration = Duration::from_secs(2);

/// Where an action is: nothing, running, done, or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ActionPhase {
    /// No result is shown; the control shows its default label.
    Idle,
    /// Running. Holds the verb (`Pushing`); the line shows it with `…`.
    Pending(&'static str),
    /// Done. Holds the past-tense text (`Copied`).
    Done(String),
    /// Failed. Stays until the next action on the control.
    Failed {
        /// Error code (`E42`).
        code: String,
        /// Message.
        message: String,
    },
}

/// How a result line is announced to assistive technology.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Live {
    /// Pending and done: announced when idle.
    Polite,
    /// Failed: announced at once.
    Assertive,
}

/// The text and marks of one result line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResultLine {
    /// Line text. Empty when idle.
    pub text: String,
    /// Announcement mode.
    pub live: Live,
    /// Glyph shape, with its hue, from the state glyphs.
    pub status: Option<Status>,
}

/// The line a phase shows (patterns.md › Inline action result).
pub(crate) fn result_line(phase: &ActionPhase) -> ResultLine {
    let (text, live, status) = match phase {
        ActionPhase::Idle => (String::new(), Live::Polite, None),
        ActionPhase::Pending(verb) => (format!("{verb}…"), Live::Polite, Some(Status::Waiting)),
        ActionPhase::Done(past) => (past.clone(), Live::Polite, Some(Status::Online)),
        ActionPhase::Failed { code, message } => (
            format!("failed · {code} {message}"),
            Live::Assertive,
            Some(Status::Error),
        ),
    };
    ResultLine { text, live, status }
}

/// The phase of one action on one control. The owner calls `pending`, then `done` or
/// `failed`. `done` reverts to `Idle` after [`DONE_HOLD`], unless a later action changed
/// the phase first (the generation counts actions, so a stale revert does nothing).
#[derive(Clone, Copy)]
pub struct ActionState {
    phase: Signal<ActionPhase>,
    generation: Signal<u64>,
}

impl Default for ActionState {
    fn default() -> Self {
        Self::new()
    }
}

impl ActionState {
    /// Idle.
    pub fn new() -> Self {
        Self {
            phase: signal(ActionPhase::Idle),
            generation: signal(0),
        }
    }

    /// The phase, for rendering.
    pub(crate) fn phase(&self) -> Signal<ActionPhase> {
        self.phase
    }

    /// The action started (`verb` as the pending text, e.g. `Pushing`).
    pub fn pending(&self, verb: &'static str) {
        self.next_generation();
        self.phase.set(ActionPhase::Pending(verb));
    }

    /// The action finished; the line shows `past` for [`DONE_HOLD`].
    pub fn done(&self, past: impl Into<String>) {
        let generation = self.next_generation();
        let past = past.into();
        self.phase.set(ActionPhase::Done(past.clone()));
        let (phase, current) = (self.phase, self.generation);
        drop(set_timeout(DONE_HOLD, move || {
            if current.get() == generation && phase.get() == ActionPhase::Done(past) {
                phase.set(ActionPhase::Idle);
            }
        }));
    }

    /// The action failed. The line stays until the next action.
    pub fn failed(&self, code: impl Into<String>, message: impl Into<String>) {
        self.next_generation();
        self.phase.set(ActionPhase::Failed {
            code: code.into(),
            message: message.into(),
        });
    }

    fn next_generation(&self) -> u64 {
        let next = self.generation.get() + 1;
        self.generation.set(next);
        next
    }
}

/// The result line beside a control. Empty when idle; the text sits in a live region.
pub(crate) fn action_result(state: &ActionState) -> View {
    let phase = state.phase();
    view().flex_none().child(dynamic(move || {
        let line = result_line(&phase.get());
        let hue = match line.live {
            Live::Polite => color::FG_DIM,
            Live::Assertive => state::ERROR,
        };
        let region = match line.live {
            Live::Polite => LiveRegion::Polite,
            Live::Assertive => LiveRegion::Assertive,
        };
        let row = hrow(space::SP_1).accessibility_live_region(move || region);
        if line.text.is_empty() {
            return row;
        }
        row.when_some(line.status, |r, s| r.child(state_glyph(s)))
            .child(meta(line.text).text_color(hue))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_shows_the_verb_with_an_ellipsis_and_polite_live() {
        let line = result_line(&ActionPhase::Pending("Pushing"));
        assert_eq!(line.text, "Pushing…");
        assert_eq!(line.live, Live::Polite);
    }

    #[test]
    fn done_shows_the_past_tense_and_polite_live() {
        let line = result_line(&ActionPhase::Done("Copied".into()));
        assert_eq!(line.text, "Copied");
        assert_eq!(line.live, Live::Polite);
    }

    #[test]
    fn failed_names_the_code_and_is_assertive() {
        let line = result_line(&ActionPhase::Failed {
            code: "E42".into(),
            message: "relay refused".into(),
        });
        assert_eq!(line.text, "failed · E42 relay refused");
        assert_eq!(line.live, Live::Assertive);
    }

    #[test]
    fn done_holds_for_two_seconds() {
        assert_eq!(DONE_HOLD, std::time::Duration::from_secs(2));
    }
}
