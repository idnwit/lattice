//! Thin GPUI rendering over the `describe` mapping layer.

pub(crate) mod add_worker;
pub(crate) mod app_picker;
mod button;
pub(crate) mod chrome;
mod pane;
pub(crate) mod project_create;
pub(crate) mod projects;
mod style;
mod terminal;
mod tree;

use gpui::{
    ClickEvent, Context, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    AppPickerTarget, ChromeInput, SessionFrame, ShellFrame, ShellInput, ShellSurface, TabFrame,
    WorkerId, WorkspaceFrame,
};

use crate::describe::pane::describe_pane;
use crate::tokens::{color, focus, radius, row, space, typo};
use crate::view::{DeckView, Inputs};
use button::{ButtonVariant, styled_button};
use chrome::{panel, rail, status_bar, title_bar};
use pane::{empty_state, pane};
use style::{HAIRLINE, body, element_id, focus_ring, focus_tab, typed};

// TBD: panel widths are not defined in docs/specs/ui or tokens.json. Which
// widths do the worker and tools panels use? Until the spec answers, these
// measurements stay local and are not tokens.
/// Worker panel width in points.
const WORKER_PANEL_WIDTH: f32 = 224.0;
/// Tools panel width in points.
const TOOLS_PANEL_WIDTH: f32 = 280.0;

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
    /// Window, for focus queries.
    pub(crate) window: &'a Window,
    /// View context, for listeners and focus handles.
    pub(crate) cx: &'a Context<'c, DeckView>,
}

/// The whole desktop frame of `docs/specs/ui/00-frame.md`.
pub(crate) fn shell(frame: &ShellFrame, ui: &mut Ui) -> Stateful<Div> {
    let tools = frame.tools_panel();
    let active_worker = frame
        .workers()
        .iter()
        .find(|entry| entry.active())
        .map(|entry| entry.id().clone());
    // TBD: which section label does the tools panel use? `Tools` is interim;
    // 00-frame.md names the regions only.
    let middle = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h(px(0.0))
        .child(rail(frame.workers(), ui))
        .when(!ui.sidebar_collapsed, |middle| {
            middle.child(projects::worker_panel(frame, WORKER_PANEL_WIDTH, ui))
        })
        .child(workspace(
            frame.workspace(),
            active_worker.as_ref(),
            frame.title_bar().worker_title(),
            frame.workers().is_empty(),
            ui,
        ));
    // The tools panel is hidden when empty (00-frame.md, Tools panel).
    let middle = if tools.is_empty() {
        middle
    } else {
        middle.child(panel(
            "Tools",
            TOOLS_PANEL_WIDTH,
            tools,
            ShellSurface::Tools,
            ui,
        ))
    };
    let shell_focus = ui.inputs.focus_handle(SHELL_SCOPE, ui.cx);
    div()
        .id(element_id(SHELL_SCOPE))
        .track_focus(&shell_focus)
        .flex()
        .flex_col()
        .size_full()
        .relative()
        .bg(color::BG_0)
        .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
            view.key_down_shell(event, window, cx);
        }))
        .child(title_bar(frame.title_bar(), ui))
        .child(middle)
        .child(status_bar(frame.title_bar(), frame.status_bar(), ui))
        .children(add_worker::overlay(frame.add_worker(), frame.workers(), ui))
        .children(project_create::overlay(frame.project_create(), ui))
        .children(app_picker::overlay(frame.app_picker(), ui))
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
/// `first_run` is `frame.workers().is_empty()`: with no pinned worker the
/// workspace shows the AW-1 first-run empty state instead of the no-workspace
/// state. Once one worker is pinned it never returns (AW-4).
fn workspace(
    workspace: &WorkspaceFrame,
    active_worker: Option<&WorkerId>,
    worker_title: &str,
    first_run_state: bool,
    ui: &mut Ui,
) -> Div {
    let region = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0));
    if first_run_state {
        return region.child(first_run(ui));
    }
    let Some(session) = workspace.selected_session() else {
        // TBD: what is the FB-20 empty-state copy of the workspace? `No
        // workspace` and its detail are interim copy from `lattice-deck-ui`.
        return region.child(empty_state(
            "No workspace",
            "Placements appear here when the worker publishes them",
        ));
    };
    let Some(worker) = active_worker else {
        return region.child(empty_state(
            "No workspace",
            "Placements appear here when the worker publishes them",
        ));
    };
    let Some(tab) = session.tabs().iter().find(|tab| tab.active()) else {
        return region.child(empty_session(session, ui));
    };
    region
        .child(tab_bar(session, worker, ui))
        .child(active_tab_panes(tab, worker_title, ui))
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
        .border_b(px(HAIRLINE))
        .border_color(color::LINE);
    for tab in session.tabs() {
        bar = bar.child(tab_row(tab, worker, ui));
    }
    bar.child(div().flex_1()).child(tab_add(session, ui))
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
            let _delivery = view.emit(open.clone(), cx);
        }))
        .child(body("+", color::FG_MUTED))
}

/// One tab row: click or keyboard activation selects it (WS-51).
///
/// Active: `bg/3` plus the `focus/tab`-wide top bar in `accent` (shape and
/// hue, never hue alone).
fn tab_row(tab: &TabFrame, worker: &WorkerId, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("tab:{}", tab.id());
    let scope = format!("chrome:tab:{}", tab.id());
    let active = tab.active();
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let select = ShellInput::Chrome(ChromeInput::SelectTab {
        worker: worker.clone(),
        tab_id: tab.id().to_owned(),
    });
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
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .when(active, |row| row.bg(color::BG_3))
        .cursor_pointer()
        .when(!active, |row| {
            row.hover(|style| style.bg(color::BG_2))
                .active(|style| style.bg(color::BG_4))
        })
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Tab selection is device-local chrome; it changes no shared state.
            let _delivery = view.emit(select.clone(), cx);
        }))
        .child(typed(
            tab.title().to_owned(),
            typo::MONO_UI,
            if active { color::FG } else { color::FG_MUTED },
        ));
    if active {
        let mark = format!("tab-active:{}", tab.id());
        row.child(
            div()
                .id(element_id(mark.clone()))
                .debug_selector(move || mark)
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(focus::TAB_WIDTH))
                .bg(color::ACCENT),
        )
    } else {
        row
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
