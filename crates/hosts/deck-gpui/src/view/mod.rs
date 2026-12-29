//! The GPUI deck view: owns the latest shell frame and device-local input drafts.

mod add_worker;
mod add_worker_local;
mod app_picker;
pub(crate) mod app_settings;
pub(crate) mod composition;
mod destructive_confirm;
mod draft;
pub(crate) mod ime;
pub(crate) mod ime_handler;
mod ime_keys;
pub(crate) mod overlays;
mod project_create;
pub(crate) mod recorder;
mod rename;
mod stale;
mod terminal;
pub(crate) mod terminal_drag;
pub(crate) mod terminal_input;
pub(crate) mod terminal_scroll;
pub(crate) mod terminal_state;
pub(crate) mod windows;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gpui::{
    App, Context, FocusHandle, IntoElement, KeyDownEvent, Keystroke, Pixels, Point, Render, Window,
};
use lattice_deck_model::{
    AppPickerTarget, ChromeInput, ShellFrame, ShellInput, ShellSurface, ViewerInput, WindowKey,
};
use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use crate::render;
use crate::render::SHELL_SCOPE;
use crate::render::context_menu::{CONTEXT_MENU_BACKDROP_SELECTOR, ContextMenu, ContextMenuTarget};
use crate::render::settings::{SettingsScope, SettingsSection};
use crate::shortcuts::{Action, Platform, Resolved};
use add_worker::AddWorkerView;
use app_picker::AppPickerView;
use app_settings::AppSettingsState;
use destructive_confirm::DestructiveConfirmView;
use draft::{DraftEdit, edit_draft};
use overlays::OverlayState;
use project_create::ProjectCreateView;
use recorder::KeyboardState;
use rename::RenameView;
use terminal_drag::PointerState;
use terminal_input::{HeldKeys, chord_of, has_us_symbols};
use terminal_state::TerminalStates;
use windows::WindowState;

/// Host verdict on one emitted input.
///
/// A submitted draft is cleared only after `Accepted`; a `Refused` input keeps
/// the typed text so nothing the user wrote is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The input was routed.
    Accepted,
    /// The input was refused and not delivered.
    Refused,
}

/// Host answer to one input: the delivery verdict and, when routing changed
/// the deck model, the frame to show next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinkReply {
    /// Delivery verdict of the input.
    pub delivery: Delivery,
    /// Frame after routing; `DeckView` shows it once the sink returns.
    pub frame: Option<ShellFrame>,
}

/// Host callback receiving every chrome or viewer input for routing through
/// `DeckModel::route_input`.
///
/// The sink runs while the `DeckView` is being updated, so it never touches
/// the view: it returns the next frame in its `SinkReply` instead.
pub type InputSink = Rc<dyn Fn(ShellInput, &mut App) -> SinkReply>;

/// GPUI view rendering one `ShellFrame`.
///
/// The view is a generic interpreter: it holds no app logic and no
/// app-specific branch, and every intent goes to the host as `ShellInput`.
pub struct DeckView {
    frame: ShellFrame,
    on_input: InputSink,
    inputs: Inputs,
    add_worker_surface: AddWorkerView,
    add_worker_return_focus: Option<String>,
    project_create_surface: ProjectCreateView,
    project_create_return_focus: Option<String>,
    project_create_restore_focus: bool,
    app_picker_surface: AppPickerView,
    app_picker_return_focus: Option<String>,
    app_picker_restore_focus: bool,
    rename_surface: RenameView,
    rename_return_focus: Option<String>,
    rename_restore_focus: bool,
    destructive_confirm_surface: DestructiveConfirmView,
    destructive_confirm_return_focus: Option<String>,
    destructive_confirm_restore_focus: bool,
    last_focused_terminal: Option<String>,
    initial_focus_done: bool,
    sidebar_collapsed: bool,
    tools_panel_hidden: bool,
    rail_workers_compact: bool,
    rail_sessions_compact: bool,
    stats_expanded: bool,
    settings_mode: Option<SettingsScope>,
    settings_section: SettingsSection,
    keys: KeyboardState,
    app_settings: AppSettingsState,
    pub(crate) ime: ime::ImeState,
    /// Physical Shift state at the latest key-down.
    shift_held: bool,
    context_menu: Option<ContextMenu>,
    context_menu_focus_pending: bool,
    context_menu_return_focus: Option<String>,
    window_state: WindowState,
}

impl DeckView {
    /// A view showing `frame`; `on_input` receives every user input.
    pub fn new(frame: ShellFrame, on_input: InputSink) -> Self {
        Self {
            frame,
            on_input,
            inputs: Inputs::default(),
            add_worker_surface: AddWorkerView::Closed,
            add_worker_return_focus: None,
            project_create_surface: ProjectCreateView::Closed,
            project_create_return_focus: None,
            project_create_restore_focus: false,
            app_picker_surface: AppPickerView::Closed,
            app_picker_return_focus: None,
            app_picker_restore_focus: false,
            rename_surface: RenameView::Closed,
            rename_return_focus: None,
            rename_restore_focus: false,
            destructive_confirm_surface: DestructiveConfirmView::Closed,
            destructive_confirm_return_focus: None,
            destructive_confirm_restore_focus: false,
            last_focused_terminal: None,
            initial_focus_done: false,
            sidebar_collapsed: false,
            tools_panel_hidden: false,
            rail_workers_compact: false,
            rail_sessions_compact: false,
            stats_expanded: false,
            settings_mode: None,
            settings_section: SettingsSection::default(),
            keys: KeyboardState::default(),
            app_settings: AppSettingsState::default(),
            ime: ime::ImeState::default(),
            shift_held: false,
            context_menu: None,
            context_menu_focus_pending: false,
            context_menu_return_focus: None,
            window_state: WindowState::default(),
        }
    }

    /// Replaces the shown frame and schedules a redraw when it differs.
    ///
    /// For frames that arrive outside input handling, such as sync updates:
    /// call it from a spawned task or a `cx.defer` callback, never from
    /// inside the `InputSink`.
    pub fn set_frame(&mut self, frame: ShellFrame, cx: &mut Context<Self>) {
        if frame != self.frame {
            self.frame = frame;
            cx.notify();
        }
    }

    /// Sends one input to the host and shows the frame it returns.
    ///
    /// A pane input redraws only when that frame differs (IN-28): a redraw
    /// scheduled by every key makes GPUI draw before each next key, and the
    /// screen then stops while keys keep arriving.
    pub(crate) fn emit(&mut self, input: ShellInput, cx: &mut Context<Self>) -> Delivery {
        let sink = Rc::clone(&self.on_input);
        let pane_input = matches!(input, ShellInput::Viewer(_));
        let reply = sink(input, cx);
        let mut changed = false;
        if let Some(frame) = reply.frame {
            changed = frame != self.frame;
            self.frame = frame;
        }
        if changed || !pane_input {
            cx.notify();
        }
        reply.delivery
    }

    /// Edits the draft of `target` and submits it on enter (IN `Submit`).
    pub(crate) fn key_down(
        &mut self,
        target: &InputTarget,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let bound =
            self.is_bound(&event.keystroke, cx) || self.defer_text_key(&event.keystroke, cx);
        let draft = self.inputs.drafts.entry(target.scope.clone()).or_default();
        match edit_draft(draft, &event.keystroke, bound) {
            DraftEdit::Submit => {
                let text = draft.clone();
                let input = ShellInput::Viewer(ViewerInput::new(
                    target.instance.clone(),
                    target.surface,
                    target.key.clone(),
                    InputEvent::Submit { text },
                ));
                if self.emit(input, cx) == Delivery::Accepted {
                    self.inputs.drafts.remove(&target.scope);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            DraftEdit::Changed => {
                cx.notify();
                cx.stop_propagation();
            }
            DraftEdit::Ignored => {}
        }
    }

    /// Records the Shift state that keystrokes do not carry.
    pub(crate) fn record_held_shift(&mut self, held: bool) {
        self.shift_held = held;
    }

    pub(crate) fn held_keys(&self, cx: &App) -> HeldKeys {
        HeldKeys {
            shift: self.shift_held,
            us_symbols: has_us_symbols(cx.keyboard_layout().name()),
        }
    }

    /// What the deck does with `keystroke`, if it takes it.
    fn resolved_chord(&self, keystroke: &Keystroke, cx: &App) -> Option<Resolved> {
        let chord = chord_of(keystroke, self.held_keys(cx))?;
        let platform = Platform::from_mac(cx.platform_info().is_mac());
        self.shortcuts().resolve(chord, platform)
    }

    /// Whether `keystroke` is a deck chord rather than text.
    pub(crate) fn is_bound(&self, keystroke: &Keystroke, cx: &App) -> bool {
        self.resolved_chord(keystroke, cx).is_some()
    }

    /// Runs one deck chord; returns `true` when the deck took it.
    ///
    /// Terminal actions act only in a terminal, so they are not taken here.
    pub(crate) fn dispatch_chrome_chord(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.resolved_chord(keystroke, cx) {
            None => return false,
            Some(Resolved::Action(action)) => return self.run_deck_action(action, cx),
            Some(Resolved::Worker(index)) => self.select_worker_slot(index, cx),
            Some(Resolved::PaneFocus { forward }) => self.cycle_pane_focus(forward, cx),
            Some(Resolved::Swallow) => {}
        }
        true
    }

    fn run_deck_action(&mut self, action: Action, cx: &mut Context<Self>) -> bool {
        match action {
            // Only the main window has them (WN-5).
            Action::ToggleSidebar | Action::ToggleToolsPanel | Action::Settings
                if *self.frame.window() != WindowKey::Main => {}
            Action::ToggleSidebar => self.toggle_sidebar(cx),
            Action::ToggleToolsPanel => self.toggle_tools_panel(cx),
            Action::Settings => self.toggle_deck_settings(cx),
            Action::ForceKillTab => self.open_force_kill_confirm(cx),
            Action::NewTab => self.open_new_tab(cx),
            Action::OpenInNewWindow => self.move_to_window(cx),
            // `select_worker` resolves to a slot, and the rest need a terminal.
            _ => return false,
        }
        true
    }

    fn select_worker_slot(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.frame.workers().get(index) else {
            return;
        };
        let worker_id = entry.id().clone();
        self.close_settings(cx);
        let _delivery = self.emit(ShellInput::Chrome(ChromeInput::SelectWorker(worker_id)), cx);
    }

    fn open_new_tab(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.frame.workspace().selected_session() else {
            return;
        };
        // Its tab bar is in another window, or this window has none (WN-5).
        if session.elsewhere() {
            return;
        }
        let target = AppPickerTarget::new_tab(session.id().to_owned());
        let _delivery = self.emit(ShellInput::Chrome(ChromeInput::OpenAppPicker(target)), cx);
    }

    fn cycle_pane_focus(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(session) = self.frame.workspace().selected_session() else {
            return;
        };
        let Some(tab) = session.tabs().iter().find(|tab| tab.active()) else {
            return;
        };
        if tab.elsewhere() {
            return;
        }
        let placements = tab.placements();
        if placements.len() <= 1 {
            return;
        }
        let current = placements
            .iter()
            .position(|placement| placement.focused())
            .unwrap_or(0);
        let next = if forward {
            (current + 1) % placements.len()
        } else {
            (current + placements.len() - 1) % placements.len()
        };
        let placement_id = placements[next].id().to_owned();
        let _delivery = self.emit(
            ShellInput::Chrome(ChromeInput::FocusPlacement { placement_id }),
            cx,
        );
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        let _ = self.clear_context_menu();
        cx.notify();
    }

    /// Shows or hides the tools panel; a manual hide sticks (FR-38).
    pub(crate) fn toggle_tools_panel(&mut self, cx: &mut Context<Self>) {
        // FR-41: inert while the panel has no visible fragments.
        if self.frame.tools_panel().is_empty() {
            return;
        }
        self.tools_panel_hidden = !self.tools_panel_hidden;
        cx.notify();
    }

    pub(crate) fn toggle_rail_workers_compact(&mut self, cx: &mut Context<Self>) {
        self.rail_workers_compact = !self.rail_workers_compact;
        cx.notify();
    }

    pub(crate) fn toggle_rail_sessions_compact(&mut self, cx: &mut Context<Self>) {
        self.rail_sessions_compact = !self.rail_sessions_compact;
        cx.notify();
    }

    pub(crate) fn toggle_stats_expanded(&mut self, cx: &mut Context<Self>) {
        self.stats_expanded = !self.stats_expanded;
        cx.notify();
    }

    pub(crate) fn toggle_deck_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_mode = match self.settings_mode {
            Some(SettingsScope::Deck) => None,
            _ => Some(SettingsScope::Deck),
        };
        let _ = self.clear_context_menu();
        self.emit_settings_active(cx);
    }

    pub(crate) fn open_worker_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_mode = Some(SettingsScope::Worker);
        let _ = self.clear_context_menu();
        self.emit_settings_active(cx);
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings_mode.take().is_some() {
            let _ = self.clear_context_menu();
            self.emit_settings_active(cx);
        }
    }

    /// Tells the model whether settings suppresses the focus context (FU-3).
    fn emit_settings_active(&mut self, cx: &mut Context<Self>) {
        let active = self.settings_mode.is_some();
        let _delivery = self.emit(
            ShellInput::Chrome(ChromeInput::SetSettingsActive { active }),
            cx,
        );
    }

    pub(crate) fn select_settings_section(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        self.settings_section = section;
        cx.notify();
    }

    pub(crate) fn open_context_menu(
        &mut self,
        target: ContextMenuTarget,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = Some(ContextMenu { target, position });
        self.context_menu_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.clear_context_menu() {
            cx.notify();
        }
    }

    fn clear_context_menu(&mut self) -> bool {
        if self.context_menu.take().is_some() {
            self.context_menu_focus_pending = false;
            self.last_focused_terminal = None;
            return true;
        }
        false
    }

    /// Device-local focus scope for tests.
    #[cfg(test)]
    pub(crate) fn focused_scope(&self, window: &Window) -> Option<String> {
        self.inputs.focused_scope(window)
    }

    pub(super) fn capture_modal_return_focus(
        &mut self,
        window: &Window,
        is_own_scope: fn(&str) -> bool,
    ) -> Option<String> {
        let current = self
            .inputs
            .focused_scope(window)
            .filter(|scope| !is_own_scope(scope) && scope != CONTEXT_MENU_BACKDROP_SELECTOR);
        current.or_else(|| self.context_menu_return_focus.take())
    }

    pub(super) fn restore_modal_focus(
        &mut self,
        stored: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = stored
            .as_deref()
            .and_then(|scope| self.inputs.focus.get(scope).cloned())
            .or_else(|| {
                self.last_focused_terminal
                    .as_deref()
                    .and_then(|scope| self.inputs.focus.get(scope).cloned())
            })
            .or_else(|| self.inputs.focus.get(SHELL_SCOPE).cloned());
        if let Some(handle) = target {
            handle.focus(window, cx);
            return;
        }
        window.blur(cx);
    }

    pub(super) fn cycle_focus_scopes(
        &mut self,
        scopes: &[&str],
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if scopes.is_empty() {
            return;
        }
        let current = self.inputs.focused_scope(window);
        let index = current
            .as_deref()
            .and_then(|scope| scopes.iter().position(|candidate| *candidate == scope));
        let next = match (index, backward) {
            (Some(index), false) => (index + 1) % scopes.len(),
            (Some(index), true) => (index + scopes.len() - 1) % scopes.len(),
            (None, false) => 0,
            (None, true) => scopes.len() - 1,
        };
        if let Some(scope) = scopes.get(next).copied() {
            self.focus_scope(scope, window, cx);
        }
    }
    fn advance_modal_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.advance_add_worker_view(window, cx);
        self.sync_countdown(cx);
        self.advance_project_create_view(window, cx);
        self.advance_app_picker_view(window, cx);
        self.advance_rename_view(window, cx);
        self.advance_destructive_confirm_view(window, cx);
        if self.context_menu.is_none() {
            self.context_menu_return_focus = None;
        }
    }

    fn focus_pending_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.context_menu_focus_pending)
            && self.context_menu.is_some()
            && let Some(handle) = self
                .inputs
                .focus
                .get(CONTEXT_MENU_BACKDROP_SELECTOR)
                .cloned()
        {
            if self.context_menu_return_focus.is_none() {
                self.context_menu_return_focus = self
                    .inputs
                    .focused_scope(window)
                    .filter(|scope| scope != CONTEXT_MENU_BACKDROP_SELECTOR);
            }
            handle.focus(window, cx);
        }
    }

    fn apply_modal_focus_restores(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_project_create_focus_restore(window, cx);
        self.apply_app_picker_focus_restore(window, cx);
        self.apply_rename_focus_restore(window, cx);
        self.apply_destructive_confirm_focus_restore(window, cx);
    }
}

impl Render for DeckView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch_window_focus(window, cx);
        self.watch_window_activation(window, cx);
        self.sync_window_title(window);
        self.inputs.overlays.retain_shown(&self.frame);
        self.advance_recorder(window);
        self.inputs.seen.clear();
        self.advance_modal_views(window, cx);
        if !self.initial_focus_done {
            self.initial_focus_done = true;
            if window.focused(cx).is_none() {
                let handle = self.inputs.focus_handle(SHELL_SCOPE, cx);
                handle.focus(window, cx);
            }
        }
        self.drop_unfocused_composition(window);
        let macos = cx.platform_info().is_mac();
        let element = render::shell(
            &self.frame,
            &mut render::Ui {
                inputs: &mut self.inputs,
                sidebar_collapsed: self.sidebar_collapsed,
                tools_panel_hidden: self.tools_panel_hidden,
                rail_workers_compact: self.rail_workers_compact,
                rail_sessions_compact: self.rail_sessions_compact,
                stats_expanded: self.stats_expanded,
                settings_mode: self.settings_mode,
                settings_section: &self.settings_section,
                macos,
                ime: &self.ime,
                keys: &self.keys,
                app_settings: &self.app_settings,
                context_menu: self.context_menu.as_ref(),
                window,
                cx,
            },
        );
        self.focus_pending_context_menu(window, cx);
        self.apply_terminal_focus(window, cx);
        self.inputs.retain_seen();
        let worker = overlays::active_worker(&self.frame);
        self.inputs.terminals.show_worker(worker);
        self.reconcile_drag(cx);
        self.apply_modal_focus_restores(window, cx);
        self.apply_recorder_focus(window, cx);
        self.apply_app_settings_focus(window, cx);
        if self.inputs.focused_scope(window).is_none() {
            let handle = self.inputs.focus_handle(SHELL_SCOPE, cx);
            handle.focus(window, cx);
        }
        element
    }
}

/// Address of one rendered `Input` node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InputTarget {
    /// Device-local identity: surface, instance, and node lineage.
    pub(crate) scope: String,
    /// Target instance.
    pub(crate) instance: InstanceId,
    /// Surface the node lives in.
    pub(crate) surface: ShellSurface,
    /// View-node key.
    pub(crate) key: String,
}

/// Drafts and focus handles of the inputs rendered by the last frame.
#[derive(Default)]
pub(crate) struct Inputs {
    drafts: BTreeMap<String, String>,
    focus: BTreeMap<String, FocusHandle>,
    seen: BTreeSet<String>,
    pub(crate) terminals: TerminalStates,
    pub(crate) pointer: PointerState,
    pub(crate) overlays: OverlayState,
    pub(crate) add_worker: add_worker_local::AddWorkerLocal,
}

impl Inputs {
    /// Current draft of `scope` without marking anything rendered.
    pub(crate) fn draft(&self, scope: &str) -> Option<String> {
        self.drafts.get(scope).cloned()
    }

    /// Focus handle of `scope`, marking it rendered.
    pub(crate) fn focus_handle(&mut self, scope: &str, cx: &App) -> FocusHandle {
        self.seen.insert(scope.to_owned());
        self.focus
            .entry(scope.to_owned())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Tab-stop focus handle of `scope`, marking it rendered.
    pub(crate) fn tab_stop_handle(&mut self, scope: &str, cx: &App) -> FocusHandle {
        self.focus_handle(scope, cx).tab_stop(true)
    }

    /// Focus handle and draft of the input at `scope`, marking it rendered.
    pub(crate) fn field(&mut self, scope: &str, cx: &App) -> (FocusHandle, String) {
        let handle = self.focus_handle(scope, cx);
        let draft = self.drafts.get(scope).cloned().unwrap_or_default();
        (handle, draft)
    }

    /// Scope of the currently focused element among rendered inputs.
    fn focused_scope(&self, window: &Window) -> Option<String> {
        self.focus
            .iter()
            .find_map(|(scope, handle)| handle.is_focused(window).then(|| scope.clone()))
    }

    /// Drops drafts and handles of inputs the last frame did not render, which
    /// bounds both maps by the rendered inputs.
    fn retain_seen(&mut self) {
        let seen = &self.seen;
        self.drafts.retain(|scope, _| seen.contains(scope));
        self.focus.retain(|scope, _| seen.contains(scope));
        self.terminals.retain_seen(seen);
    }
}
