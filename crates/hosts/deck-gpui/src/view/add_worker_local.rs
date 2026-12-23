//! View-local add-worker state: the countdown redraw, the command copy, and
//! the `paired` notice (AW-10, AW-13).

use std::time::{Duration, Instant};

use gpui::{ClipboardItem, Context, Task};
use lattice_deck_model::{AddWorkerFrame, AddWorkerPhase};

use super::DeckView;
use crate::describe::add_worker::PAIR_COMMAND;
use crate::render::add_worker::PASTE_SCOPE;

/// How long `Copied` and the `paired` notice stay (patterns.md › Inline
/// action result: done text stays for 2 seconds).
const DONE_TIME: Duration = Duration::from_secs(2);

/// Step of the countdown (AW-10: the seconds that are left).
const COUNTDOWN_STEP: Duration = Duration::from_secs(1);

/// Device-local add-worker state; every timer stops when dropped.
#[derive(Default)]
pub(crate) struct AddWorkerLocal {
    /// The redraw timer of the deadline it counts down to.
    ticker: Option<(Instant, Task<()>)>,
    copied: Option<Task<()>>,
    paired: Option<(String, Task<()>)>,
}

impl AddWorkerLocal {
    /// Whether the command was copied a moment ago.
    pub(crate) fn copied(&self) -> bool {
        self.copied.is_some()
    }

    /// Name of the worker that was just paired.
    pub(crate) fn paired(&self) -> Option<&str> {
        self.paired.as_ref().map(|(name, _)| name.as_str())
    }
}

/// Runs `done` after [`DONE_TIME`].
fn expire(cx: &mut Context<DeckView>, done: fn(&mut DeckView)) -> Task<()> {
    cx.spawn(async move |view, cx| {
        cx.background_executor().timer(DONE_TIME).await;
        // A dropped view has nothing left to hide.
        view.update(cx, |view, cx| {
            done(view);
            cx.notify();
        })
        .ok();
    })
}

/// Redraws at every whole second left until `deadline`.
fn countdown(deadline: Instant, cx: &mut Context<DeckView>) -> Task<()> {
    cx.spawn(async move |view, cx| {
        loop {
            let left = deadline.saturating_duration_since(cx.background_executor().now());
            if left.is_zero() {
                return;
            }
            let step = match left.subsec_nanos() {
                0 => COUNTDOWN_STEP,
                part => Duration::from_nanos(part.into()),
            };
            cx.background_executor().timer(step).await;
            if view.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
}

impl DeckView {
    /// Shows `paired · <name>` for a moment (AW-13).
    pub fn show_paired_notice(&mut self, name: impl Into<String>, cx: &mut Context<Self>) {
        let expiry = expire(cx, |view| view.inputs.add_worker.paired = None);
        self.inputs.add_worker.paired = Some((name.into(), expiry));
        cx.notify();
    }

    /// Copies the worker command of step 1 (AW-5).
    pub(crate) fn copy_pair_command(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(PAIR_COMMAND.to_owned()));
        let expiry = expire(cx, |view| view.inputs.add_worker.copied = None);
        self.inputs.add_worker.copied = Some(expiry);
        cx.notify();
    }

    /// Keeps one countdown timer while an attempt with a deadline is shown,
    /// and none otherwise.
    pub(super) fn sync_countdown(&mut self, cx: &mut Context<Self>) {
        let wanted = match self.frame.add_worker() {
            AddWorkerFrame::Dialog(dialog) => match dialog.phase() {
                AddWorkerPhase::Connecting { deadline, .. } => *deadline,
                AddWorkerPhase::Idle | AddWorkerPhase::Failed { .. } => None,
            },
            AddWorkerFrame::Closed => None,
        };
        let local = &mut self.inputs.add_worker;
        if local.ticker.as_ref().map(|(until, _)| *until) != wanted {
            local.ticker = wanted.map(|until| (until, countdown(until, cx)));
        }
        if matches!(self.frame.add_worker(), AddWorkerFrame::Closed) {
            self.inputs.add_worker.copied = None;
        }
    }

    /// Whether a countdown timer is held.
    #[cfg(test)]
    pub(crate) fn countdown_running(&self) -> bool {
        self.inputs.add_worker.ticker.is_some()
    }
}

impl super::Inputs {
    /// Whether the paste field holds anything to connect with.
    pub(crate) fn has_pair_info(&self) -> bool {
        self.draft(PASTE_SCOPE)
            .is_some_and(|draft| !draft.trim().is_empty())
    }
}
