//! The new-rows button, the clipboard notice, and the window activation both
//! the notice and a drag depend on (`docs/specs/ui/12-terminal-overlays.md`).

use std::time::Duration;

use gpui::{ClipboardItem, Context, Subscription, Task, Window};
use lattice_deck_model::{ShellFrame, WorkerId, WorkerRailEntry};
use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use super::DeckView;
use super::terminal_state::TerminalInputTarget;

/// How long the clipboard notice stays (TO-7).
pub(crate) const CLIPBOARD_NOTICE_TIME: Duration = Duration::from_secs(2);

/// What became of one viewer clipboard write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum ClipboardWrite {
    /// Passed to the platform clipboard and reported by the notice.
    Written,
    /// Dropped because the deck window is in the background (EF-31).
    Background,
}

/// Device-local state of the overlays.
#[derive(Default)]
pub(crate) struct OverlayState {
    activation: Option<Subscription>,
    window_active: bool,
    notice: Option<ClipboardNotice>,
}

/// The report of one clipboard write; it never holds the text (TO-9).
struct ClipboardNotice {
    /// Instance ids repeat across workers (ID-36).
    worker: Option<WorkerId>,
    placement: String,
    instance: InstanceId,
    characters: usize,
    /// Dropping it cancels the expiry.
    _expiry: Task<()>,
}

pub(crate) fn active_worker(frame: &ShellFrame) -> Option<&WorkerId> {
    let entry = frame.workers().iter().find(|worker| worker.active());
    entry.map(WorkerRailEntry::id)
}

impl OverlayState {
    /// Characters of the notice shown on this pane.
    pub(crate) fn copied(&self, placement: &str, instance: &InstanceId) -> Option<usize> {
        self.notice
            .as_ref()
            .filter(|notice| notice.placement == placement && notice.instance == *instance)
            .map(|notice| notice.characters)
    }

    /// Drops the notice of a pane that left the screen (TO-15).
    pub(crate) fn retain_shown(&mut self, frame: &ShellFrame) {
        let Some(notice) = &self.notice else {
            return;
        };
        let same_worker = notice.worker.as_ref() == active_worker(frame);
        let shown = frame.workspace().active_tab().is_some_and(|tab| {
            tab.placements().iter().any(|placement| {
                placement.id() == notice.placement && *placement.instance() == notice.instance
            })
        });
        if !(same_worker && shown) {
            self.notice = None;
        }
    }
}

impl DeckView {
    /// Writes a viewer's clipboard text for the focused pane, unless the
    /// window is in the background (EF-31), then reports it.
    pub fn write_viewer_clipboard(
        &mut self,
        placement_id: &str,
        instance: &InstanceId,
        text: String,
        cx: &mut Context<Self>,
    ) -> ClipboardWrite {
        if !self.inputs.overlays.window_active {
            return ClipboardWrite::Background;
        }
        let characters = text.chars().count();
        // The platforms report no write result, and a read-back can be stale
        // or block on another program's data, so the notice claims only that
        // the text was passed on (TO-5).
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_clipboard_notice(placement_id, instance, characters, cx);
        ClipboardWrite::Written
    }

    /// Shows or replaces the notice and restarts its time (TO-7, TO-8).
    fn show_clipboard_notice(
        &mut self,
        placement_id: &str,
        instance: &InstanceId,
        characters: usize,
        cx: &mut Context<Self>,
    ) {
        let expiry = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(CLIPBOARD_NOTICE_TIME).await;
            // A dropped view has no notice left to hide.
            view.update(cx, |view, cx| {
                view.inputs.overlays.notice = None;
                cx.notify();
            })
            .ok();
        });
        self.inputs.overlays.notice = Some(ClipboardNotice {
            worker: active_worker(&self.frame).cloned(),
            placement: placement_id.to_owned(),
            instance: instance.clone(),
            characters,
            _expiry: expiry,
        });
        cx.notify();
    }

    /// Follows window activation from the first render; losing it ends a drag
    /// (VT-78).
    pub(crate) fn watch_window_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inputs.overlays.activation.is_some() {
            return;
        }
        self.inputs.overlays.window_active = window.is_window_active();
        let activation = cx.observe_window_activation(window, |view, window, cx| {
            view.inputs.overlays.window_active = window.is_window_active();
            if view.inputs.overlays.window_active {
                view.window_activated(cx);
            } else {
                view.cancel_drag(cx);
            }
        });
        self.inputs.overlays.activation = Some(activation);
        // No callback comes for a window that the platform activated already.
        if self.inputs.overlays.window_active {
            self.window_activated(cx);
        }
    }

    /// Activates the new-rows button: its pane and terminal take focus, then
    /// the node gets `Press` (TO-3, TO-11).
    pub(crate) fn press_new_rows(
        &mut self,
        target: &TerminalInputTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_terminal_handle(&target.scope, window, cx);
        self.deliver_terminal(target, InputEvent::Press, cx);
    }
}
