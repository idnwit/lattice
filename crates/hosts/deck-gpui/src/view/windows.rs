//! What a deck view does for the window it is in
//! (`docs/specs/ui/14-windows.md`).

use std::rc::Rc;

use gpui::{App, Context, Entity, Window};
use lattice_deck_model::{
    ChromeInput, SessionFrame, ShellFrame, ShellInput, TabFrame, WindowKey, WorkerId,
};

use super::DeckView;
use super::overlays::active_worker;

/// Host callback told that the window of this view became active.
///
/// It runs while the `DeckView` is being updated, so it never touches the
/// view.
pub type ActivationSink = Rc<dyn Fn(&mut App)>;

/// Window state of one deck view.
#[derive(Default)]
pub(crate) struct WindowState {
    on_active: Option<ActivationSink>,
    /// The OS title last set.
    title: Option<String>,
}

impl DeckView {
    /// Tells `sink` every time the window of this view becomes active.
    #[must_use]
    pub fn with_activation(mut self, sink: ActivationSink) -> Self {
        self.window_state.on_active = Some(sink);
        self
    }

    /// Uses the shortcuts and app settings of `main`, now and after every
    /// change (WN-23).
    #[must_use]
    pub fn following(mut self, main: &Entity<Self>, cx: &mut Context<Self>) -> Self {
        self.follow(main.read(cx));
        cx.observe(main, |view, main, cx| {
            view.follow(main.read(cx));
        })
        .detach();
        self
    }

    fn follow(&mut self, main: &Self) {
        self.keys.shortcuts.clone_from(&main.keys.shortcuts);
        let speed = main.app_settings.page.scroll_speed();
        self.inputs.terminals.set_scroll_speed(speed);
    }

    /// Notes that the window became active: its focused terminal sends its
    /// size again when the terminal has another one (WN-29).
    pub(super) fn window_activated(&mut self, cx: &mut Context<Self>) {
        if let Some(sink) = self.window_state.on_active.clone() {
            sink(cx);
        }
        if self.inputs.terminals.resend_other_size() {
            cx.notify();
        }
    }

    /// Keeps the OS title on the content of a detached window (WN-6).
    pub(super) fn sync_window_title(&mut self, window: &mut Window) {
        let title = self.frame.window_title();
        if let Some(title) = title.filter(|title| self.window_state.title.as_ref() != Some(title)) {
            window.set_window_title(&title);
            self.window_state.title = Some(title);
        }
    }

    /// Detaches the active tab, or brings back what this window shows as a
    /// placeholder or as its only tab (WN-15, WN-16, WN-17).
    pub(super) fn move_to_window(&mut self, cx: &mut Context<Self>) {
        if self.settings_mode.is_some() {
            return;
        }
        let Some(input) = window_move(&self.frame) else {
            return;
        };
        let _ = self.clear_context_menu();
        let _delivery = self.emit(ShellInput::Chrome(input), cx);
    }
}

fn window_move(frame: &ShellFrame) -> Option<ChromeInput> {
    if let own @ WindowKey::Tab { .. } = frame.window() {
        return Some(ChromeInput::BringBack(own.clone()));
    }
    let worker = active_worker(frame)?;
    let session = frame.workspace().selected_session()?;
    if session.elsewhere() {
        return Some(session_move(worker, session));
    }
    Some(tab_move(worker, frame.workspace().active_tab()?))
}

/// Moves `session` of `worker` into its own window, or back from it.
pub(crate) fn session_move(worker: &WorkerId, session: &SessionFrame) -> ChromeInput {
    let window = WindowKey::Session {
        worker: worker.clone(),
        id: session.id().to_owned(),
    };
    open_or_bring_back(window, session.elsewhere())
}

/// Moves `tab` of `worker` into its own window, or back from it.
pub(crate) fn tab_move(worker: &WorkerId, tab: &TabFrame) -> ChromeInput {
    let window = WindowKey::Tab {
        worker: worker.clone(),
        id: tab.id().to_owned(),
    };
    open_or_bring_back(window, tab.elsewhere())
}

fn open_or_bring_back(window: WindowKey, elsewhere: bool) -> ChromeInput {
    if elsewhere {
        ChromeInput::BringBack(window)
    } else {
        ChromeInput::OpenInNewWindow(window)
    }
}
