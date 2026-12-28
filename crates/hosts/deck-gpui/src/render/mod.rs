//! Thin GPUI rendering over the `describe` mapping layer.

pub(crate) mod add_worker;
pub(crate) mod app_picker;
pub(crate) mod app_settings;
mod button;
mod cell_paint;
mod cell_text;
pub(crate) mod chrome;
pub(crate) mod context_menu;
pub(crate) mod destructive_confirm;
mod dialog;
pub(crate) mod ime;
pub(crate) mod keyboard_settings;
pub(crate) mod moved;
mod overlays;
mod pane;
pub(crate) mod project_create;
pub(crate) mod projects;
pub(crate) mod rename;
pub(crate) mod settings;
mod style;
mod terminal;
mod tree;
mod tree_row;
pub(crate) mod worker_stats;

use gpui::{
    ClickEvent, Context, Div, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    AppPickerTarget, ChromeInput, DestructiveTarget, LinkMark, PlacementContent, SessionFrame,
    ShellFrame, ShellInput, ShellSurface, TabFrame, WindowKey, WorkerId,
};

use crate::describe::glyph::{Glyph, GlyphShape, failed_glyph, link_glyph};
use crate::describe::pane::describe_pane;
use crate::tokens::{color, focus, layout, opacity, radius, row, space, state, typo};
use crate::view::app_settings::AppSettingsState;
use crate::view::overlays::active_worker;
use crate::view::recorder::KeyboardState;
use crate::view::windows::{session_move, tab_move};
use crate::view::{DeckView, Inputs};
use button::{ButtonVariant, styled_button};
use chrome::{panel, rail, status_bar, title_bar};
use context_menu::{ContextMenu, ContextMenuTarget};
use pane::{empty_state, pane};
use settings::{SettingsScope, SettingsSection};
use style::{body, element_id, focus_ring, focus_tab, glyph, meta, typed};

/// Device-local focus scope of the first-run add-worker action.
pub(crate) const FIRST_RUN_SCOPE: &str = "chrome:first-run-add-worker";

/// Device-local focus scope of the shell container, the initial key owner.
pub(crate) const SHELL_SCOPE: &str = "chrome/shell";

/// Debug selector of the zero-tab selected-session workspace placeholder.
pub(crate) const WORKSPACE_EMPTY_SESSION_SELECTOR: &str = "workspace-empty-session";
/// Focus scope and debug selector of the WS-53 empty-session `Open app` action.
pub(crate) const WORKSPACE_EMPTY_SESSION_OPEN_SCOPE: &str = "workspace-empty-session-open";

// TBD: what is the empty-session workspace copy (01-workspace.md WS-52)?
// `No tabs` and its detail are interim copy until the design spec answers.
/// Interim zero-tab session empty-state title.
const WORKSPACE_EMPTY_SESSION_TITLE: &str = "No tabs";
/// Interim zero-tab session empty-state detail.
const WORKSPACE_EMPTY_SESSION_DETAIL: &str = "Add an app to start this session";
// TBD: what is the WS-53 empty-session action copy (01-workspace.md)?
/// Interim WS-53 empty-session action label.
const WORKSPACE_EMPTY_SESSION_OPEN_LABEL: &str = "Open app";

/// Focus scope and debug selector of the tab-bar `+` action (WS-6).
pub(crate) const TAB_ADD_SCOPE: &str = "chrome:tab-bar-add";
/// Debug selector of the WS-9 empty-tab empty state.
pub(crate) const TAB_EMPTY_SELECTOR: &str = "chrome:tab-empty";
/// Focus scope and debug selector of the WS-9 `Open in this pane` action.
pub(crate) const TAB_EMPTY_OPEN_SCOPE: &str = "chrome:tab-empty-open";

// TBD: what is the WS-9 empty-tab copy (01-workspace.md)? `No app open` and
// its detail are interim copy until the design spec answers.
/// Interim WS-9 empty-tab title.
const TAB_EMPTY_TITLE: &str = "No app open";
/// Interim WS-9 empty-tab detail.
const TAB_EMPTY_DETAIL: &str = "Open an app in this pane";

/// Render pass state: input drafts plus the GPUI window and view context.
pub(crate) struct Ui<'a, 'c> {
    /// Drafts and focus handles.
    pub(crate) inputs: &'a mut Inputs,
    /// Whether the worker-scoped sidebar is collapsed (`⌘B`).
    pub(crate) sidebar_collapsed: bool,
    /// Whether the user hid the tools panel (`⌘⌥B`, FR-38).
    pub(crate) tools_panel_hidden: bool,
    /// Whether the collapsed rail shows only the active worker (`W ▸`).
    pub(crate) rail_workers_compact: bool,
    /// Whether the collapsed rail shows only the active session (`S ▸`).
    pub(crate) rail_sessions_compact: bool,
    /// Whether the worker stats widget lists every disk (WSTAT-27).
    pub(crate) stats_expanded: bool,
    /// Active in-deck Settings surface (`10-settings.md`), if any.
    pub(crate) settings_mode: Option<SettingsScope>,
    /// Active section inside Deck Settings.
    pub(crate) settings_section: &'a SettingsSection,
    /// Whether chord labels use macOS glyphs (`IN-24`).
    pub(crate) macos: bool,
    /// Composing text of the focused target.
    pub(crate) ime: &'a crate::view::ime::ImeState,
    /// Live shortcuts and the recorder of the Keyboard page.
    pub(crate) keys: &'a KeyboardState,
    /// Rows of the app settings page.
    pub(crate) app_settings: &'a AppSettingsState,
    /// Active right-click context menu, if any.
    pub(crate) context_menu: Option<&'a ContextMenu>,
    /// Window, for focus queries.
    pub(crate) window: &'a Window,
    /// View context, for listeners and focus handles.
    pub(crate) cx: &'a Context<'c, DeckView>,
}

impl Ui<'_, '_> {
    /// The text composing in the field or terminal at `scope`.
    pub(crate) fn composing(&self, scope: &str) -> Option<&str> {
        self.ime
            .composing(scope)
            .map(|composition| composition.text())
    }
}

/// The whole desktop frame of `docs/specs/ui/00-frame.md`.
pub(crate) fn shell(frame: &ShellFrame, ui: &mut Ui) -> Stateful<Div> {
    // A detached window has none of the shell regions (WN-3, WN-4).
    let main = *frame.window() == WindowKey::Main;
    let (tools, status) = if main {
        (frame.tools_panel(), frame.status_bar())
    } else {
        Default::default()
    };
    let show_worker_panel =
        main && !ui.sidebar_collapsed && ui.settings_mode != Some(SettingsScope::Deck);
    let middle = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h(px(0.0))
        .children(main.then(|| rail(frame, ui)))
        .when(show_worker_panel, |middle| {
            middle.child(projects::worker_panel(frame, layout::PANEL_WORKER, ui))
        })
        .child(shell_center(frame, ui))
        .when(!tools.is_empty() && !ui.tools_panel_hidden, |middle| {
            middle.child(panel(
                "Tools",
                layout::PANEL_TOOLS,
                tools,
                ShellSurface::Tools,
                ui,
            ))
        });
    let shell_focus = ui.inputs.focus_handle(SHELL_SCOPE, ui.cx);
    let shell = div()
        .id(element_id(SHELL_SCOPE))
        .track_focus(&shell_focus)
        .flex()
        .flex_col()
        .size_full()
        .relative()
        .bg(color::BG_0);
    with_shell_input(shell, ui)
        .children(main.then(|| title_bar(!tools.is_empty(), ui)))
        .child(middle)
        .child(status_bar(frame.title_bar(), status, ui))
        .children(add_worker::overlay(frame.add_worker(), ui))
        .children(add_worker::paired_notice(ui))
        .children(project_create::overlay(frame.project_create(), ui))
        .children(app_picker::overlay(frame.app_picker(), ui))
        .children(rename::overlay(frame.rename(), ui))
        .children(destructive_confirm::overlay(
            frame.destructive_confirm(),
            ui,
        ))
        .children(context_menu::overlay(frame, ui))
}

/// Attaches the shell's key and pointer handlers.
fn with_shell_input(shell: Stateful<Div>, ui: &mut Ui) -> Stateful<Div> {
    let mut shell = shell
        // Capture runs before every focused handler that matches chords.
        .capture_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
            view.record_held_shift(window.modifiers().shift);
            if view.record_key(&event.keystroke, window, cx)
                || view.take_composing_key(&event.keystroke, window, cx)
            {
                cx.stop_propagation();
            }
        }))
        .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
            view.key_down_shell(event, window, cx);
        }));
    // Each runs after the clicked button's own listener. A release that
    // clicks nothing, inside or outside the window, ends an abandoned edit.
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        shell = shell
            .on_mouse_up(button, ui.cx.listener(end_abandoned_edit))
            .on_mouse_up_out(button, ui.cx.listener(end_abandoned_edit));
    }
    shell
}

fn end_abandoned_edit(
    view: &mut DeckView,
    _: &MouseUpEvent,
    window: &mut Window,
    cx: &mut Context<DeckView>,
) {
    view.end_abandoned_recording(window, cx);
}

fn shell_center(frame: &ShellFrame, ui: &mut Ui) -> gpui::AnyElement {
    match ui.settings_mode {
        Some(SettingsScope::Deck) => return settings::deck_view(ui).into_any_element(),
        Some(SettingsScope::Worker) => {
            return settings::worker_view(frame.workers()).into_any_element();
        }
        None => {}
    }
    workspace(frame, ui).into_any_element()
}

/// First-run empty state (AW-1): one recovery action opens the paste dialog.
///
/// TBD: first-run empty-state copy is an open question of 09-add-worker.md;
/// `No workers yet` and its detail are interim copy from the pairing mockups.
fn first_run(ui: &mut Ui) -> Div {
    let open = ShellInput::Chrome(ChromeInput::OpenAddWorker);
    empty_state("No workers yet", "Add a worker to see its sessions here").child(
        styled_button(
            FIRST_RUN_SCOPE,
            "Add worker",
            ButtonVariant::Primary,
            row::ROW_MD,
            true,
            ui,
        )
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Opening the dialog is device-local chrome (FR-9).
            let _delivery = view.emit(open.clone(), cx);
        })),
    )
}

/// The selected session's tab bar and active-tab panes.
///
/// With no pinned worker the workspace shows the AW-1 first-run empty state
/// instead of the no-workspace state. Once one worker is pinned it never
/// returns (AW-4).
fn workspace(frame: &ShellFrame, ui: &mut Ui) -> Div {
    let region = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0));
    if frame.workers().is_empty() {
        return region.child(first_run(ui));
    }
    let Some(session) = frame.workspace().selected_session() else {
        // TBD: what is the FB-20 empty-state copy of the workspace? `No
        // workspace` and its detail are interim copy from `lattice-deck-ui`.
        return region.child(empty_state(
            "No workspace",
            "Placements appear here when the worker publishes them",
        ));
    };
    let Some(worker) = active_worker(frame) else {
        return region.child(empty_state(
            "No workspace",
            "Placements appear here when the worker publishes them",
        ));
    };
    let has_tab_bar = !matches!(frame.window(), WindowKey::Tab { .. });
    if has_tab_bar && session.elsewhere() {
        return region.child(moved::placeholder(session_move(worker, session), ui));
    }
    let Some(tab) = session.tabs().iter().find(|tab| tab.active()) else {
        return region.child(empty_session(session, ui));
    };
    let region = region.children(has_tab_bar.then(|| tab_bar(session, worker, ui)));
    if tab.elsewhere() {
        return region.child(moved::placeholder(tab_move(worker, tab), ui));
    }
    region.child(active_tab_panes(tab, frame.title_bar().worker_title(), ui))
}

/// WS-52 empty-session state with the WS-53 `Open app` action (AP-32).
fn empty_session(session: &SessionFrame, ui: &mut Ui) -> Stateful<Div> {
    let open = ShellInput::Chrome(ChromeInput::OpenAppPicker(AppPickerTarget::new_tab(
        session.id().to_owned(),
    )));
    let action = styled_button(
        WORKSPACE_EMPTY_SESSION_OPEN_SCOPE,
        WORKSPACE_EMPTY_SESSION_OPEN_LABEL,
        ButtonVariant::Primary,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        // Opening the picker is device-local chrome (FR-9).
        let _delivery = view.emit(open.clone(), cx);
    }));
    div()
        .id(element_id(WORKSPACE_EMPTY_SESSION_SELECTOR))
        .debug_selector(|| WORKSPACE_EMPTY_SESSION_SELECTOR.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .child(
            empty_state(
                WORKSPACE_EMPTY_SESSION_TITLE,
                WORKSPACE_EMPTY_SESSION_DETAIL,
            )
            .child(action),
        )
}

/// Tab bar of the selected session (components.md › Tabs); the trailing `+`
/// opens the app picker for a new tab (WS-6, AP-14).
fn tab_bar(session: &SessionFrame, worker: &WorkerId, ui: &mut Ui) -> Stateful<Div> {
    let mut bar = div()
        .id(element_id("chrome:tab-bar"))
        .debug_selector(|| "chrome:tab-bar".to_owned())
        .role(Role::TabList)
        .flex()
        .flex_row()
        .flex_none()
        .h(px(row::ROW_MD))
        .bg(color::BG_1)
        .border_b(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .on_click(ui.cx.listener(|view, _: &ClickEvent, window, cx| {
            view.restore_focused_terminal(window, cx);
        }));
    for tab in session.tabs() {
        bar = bar.child(tab_row(tab, worker, ui));
    }
    bar = bar.child(tab_add(session, ui));
    bar.child(div().flex_1())
        .child(tab_tool_split(
            "chrome:split-right",
            "◫",
            "Split right (not yet available)",
        ))
        .child(tab_tool_split(
            "chrome:split-down",
            "⬓",
            "Split down (not yet available)",
        ))
}

/// Split actions of the tab strip: later-slice (WS-11), so they render
/// disabled with an honest accessible label and no chord (IN-25).
fn tab_tool_split(
    scope: &'static str,
    glyph_text: &'static str,
    aria: &'static str,
) -> Stateful<Div> {
    div()
        .id(element_id(scope))
        .debug_selector(move || scope.to_owned())
        .role(Role::Button)
        .aria_label(aria)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(row::ROW_MD))
        .rounded(px(radius::R_3))
        .opacity(opacity::DISABLED_OPACITY)
        .child(body(glyph_text, color::FG_MUTED))
}

/// Trailing `+` action: opens the picker for a new tab in `session` (WS-6).
fn tab_add(session: &SessionFrame, ui: &mut Ui) -> Stateful<Div> {
    let open = ShellInput::Chrome(ChromeInput::OpenAppPicker(AppPickerTarget::new_tab(
        session.id().to_owned(),
    )));
    let focus = ui.inputs.tab_stop_handle(TAB_ADD_SCOPE, ui.cx);
    div()
        .id(element_id(TAB_ADD_SCOPE))
        .debug_selector(|| TAB_ADD_SCOPE.to_string())
        .role(Role::Button)
        .aria_label("New tab")
        .track_focus(&focus)
        .focus(focus_ring)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(row::ROW_MD))
        .rounded(px(radius::R_3))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Opening the picker is device-local chrome (FR-9).
            cx.stop_propagation();
            let _delivery = view.emit(open.clone(), cx);
        }))
        .child(body("+", color::FG_MUTED))
}

/// Tab `×` close: the same WS-57 destructive confirmation as the context
/// menu `Close`, never a direct kill.
fn tab_close(tab: &TabFrame, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("chrome:tab-close:{}", tab.id());
    let close = ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(
        DestructiveTarget::Tab {
            id: tab.id().to_owned(),
        },
    ));
    div()
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("Close tab {}", tab.title()))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(space::SP_4))
        .rounded(px(radius::R_3))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_4).text_color(color::FG))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Closing must not select the tab first.
            cx.stop_propagation();
            let _delivery = view.emit(close.clone(), cx);
        }))
        .child(meta("×"))
}

/// One tab row: click or keyboard activation selects it (WS-51).
fn tab_row(tab: &TabFrame, worker: &WorkerId, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("tab:{}", tab.id());
    let scope = format!("chrome:tab:{}", tab.id());
    let active = tab.active();
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let pane_count = tab.placements().len();
    let row = div()
        .id(element_id(selector.clone()))
        .debug_selector(move || selector)
        .role(Role::Tab)
        .aria_label(tab.title().to_owned())
        .aria_selected(active)
        .track_focus(&focus)
        .focus(focus_tab)
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(space::SP_2))
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .border_r(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .when(active, |row| row.bg(color::BG_3))
        .cursor_pointer()
        .when(!active, |row| {
            row.hover(|style| style.bg(color::BG_2))
                .active(|style| style.bg(color::BG_4))
        });
    attach_tab_handlers(row, tab, worker, ui)
        .child(glyph(tab_state_glyph(tab)))
        .child(typed(
            tab.title().to_owned(),
            typo::MONO_UI,
            if active { color::FG } else { color::FG_MUTED },
        ))
        .child(meta(format!("▦{pane_count}")))
        .child(tab_close(tab, ui))
        .when(active, |row| row.child(tab_active_mark(tab.id())))
}

fn attach_tab_handlers(
    row: Stateful<Div>,
    tab: &TabFrame,
    worker: &WorkerId,
    ui: &mut Ui,
) -> Stateful<Div> {
    let select = ShellInput::Chrome(ChromeInput::SelectTab {
        worker: worker.clone(),
        tab_id: tab.id().to_owned(),
    });
    let menu_id = tab.id().to_owned();
    let menu_title = tab.title().to_owned();
    row.on_click(ui.cx.listener(move |view, _: &ClickEvent, window, cx| {
        cx.stop_propagation();
        let _delivery = view.emit(select.clone(), cx);
        view.restore_focused_terminal(window, cx);
    }))
    .on_mouse_down(
        MouseButton::Right,
        ui.cx.listener(move |view, event: &MouseDownEvent, _, cx| {
            view.open_context_menu(
                ContextMenuTarget::Tab {
                    id: menu_id.clone(),
                    title: menu_title.clone(),
                },
                event.position,
                cx,
            );
            cx.stop_propagation();
        }),
    )
}

fn tab_active_mark(tab_id: &str) -> Stateful<Div> {
    let mark = format!("tab-active:{tab_id}");
    div()
        .id(element_id(mark.clone()))
        .debug_selector(move || mark)
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(focus::TAB_WIDTH))
        .bg(color::ACCENT)
}

/// State glyph of the busiest pane in `tab` (`components.md › Tabs`).
pub(crate) fn tab_state_glyph(tab: &TabFrame) -> Glyph {
    let placements = tab.placements();
    if placements.iter().any(|placement| {
        matches!(
            placement.content(),
            PlacementContent::FailedInstance { .. }
                | PlacementContent::Incompatible { .. }
                | PlacementContent::Unavailable { .. }
        )
    }) {
        return failed_glyph();
    }
    for mark in [
        LinkMark::ErrorSquare,
        LinkMark::Bar,
        LinkMark::DimRing,
        LinkMark::HollowRing,
        LinkMark::FilledDot,
    ] {
        if placements
            .iter()
            .any(|placement| placement.link().mark() == mark)
        {
            return link_glyph(mark);
        }
    }
    Glyph {
        shape: GlyphShape::Ring,
        hue: state::IDLE,
    }
}

/// Flat placements of the selected session's active tab (WS-26, WS-50).
///
/// A tab with zero placements shows the WS-9 empty state whose
/// `Open in this pane` action targets that existing tab (AP-15).
fn active_tab_panes(tab: &TabFrame, worker_title: &str, ui: &mut Ui) -> Div {
    let mut panes = div().flex().flex_row().flex_1().min_h(px(0.0));
    if tab.placements().is_empty() {
        let open = ShellInput::Chrome(ChromeInput::OpenAppPicker(AppPickerTarget::existing_tab(
            tab.id().to_owned(),
        )));
        let action = styled_button(
            TAB_EMPTY_OPEN_SCOPE,
            "Open in this pane",
            ButtonVariant::Primary,
            row::ROW_SM,
            true,
            ui,
        )
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Opening the picker is device-local chrome (FR-9).
            cx.stop_propagation();
            let _delivery = view.emit(open.clone(), cx);
        }));
        return panes.child(
            div()
                .id(element_id(TAB_EMPTY_SELECTOR))
                .debug_selector(|| TAB_EMPTY_SELECTOR.to_string())
                .flex()
                .flex_col()
                .flex_1()
                .child(empty_state(TAB_EMPTY_TITLE, TAB_EMPTY_DETAIL).child(action)),
        );
    }
    for placement in tab.placements() {
        panes = panes.child(pane(&describe_pane(placement), worker_title, ui));
    }
    panes
}
