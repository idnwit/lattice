//! Frame chrome: title bar, worker rail, panels, and status bar.

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    ChromeInput, ExtensionFragment, LinkMark, ShellFrame, ShellInput, ShellSurface, TitleBarFrame,
    WorkerId, WorkerRailEntry,
};

use crate::describe::glyph::{Glyph, GlyphShape, link_glyph};
use crate::describe::notice::NoticeDesc;
use crate::describe::projects::{
    ProjectRowDesc, ProjectSessionDesc, ProjectsBody, describe_projects,
};
use crate::describe::tree::describe_tree;
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::pane::notice;
use crate::render::settings::SettingsScope;
use crate::render::style::{body, element_id, focus_ring, glyph, hrow, label, meta, typed};
use crate::render::tree::{SurfaceTarget, pane_surface, surface};
use crate::tokens::{
    color, focus,
    layout::{self, HAIRLINE},
    opacity, radius, row, space, state, typo,
};

/// Focus scope and debug selector of the rail `+` entry.
pub(crate) const ADD_WORKER_OPEN_SCOPE: &str = "chrome:add-worker-open";
/// Focus scope and debug selector of the title-bar `Add worker` action.
pub(crate) const TITLE_ADD_WORKER_SCOPE: &str = "chrome:title-add-worker";
/// Focus scope and debug selector of the title-bar `⌘K` search entry.
pub(crate) const COMMAND_PALETTE_OPEN_SCOPE: &str = "chrome:command-palette-open";
/// Focus scope and debug selector of the rail all-workers `∗` entry.
pub(crate) const ALL_WORKERS_SCOPE: &str = "worker:all";
/// Focus scope and debug selector of the rail Settings (`gear`) button.
pub(crate) const SETTINGS_OPEN_SCOPE: &str = "chrome:settings-open";
/// Focus scope and debug selector of the rail `◧` sidebar toggle button.
pub(crate) const SIDEBAR_TOGGLE_SCOPE: &str = "chrome:sidebar-toggle";
/// Focus scope and debug selector of the collapsed rail `W` section toggle.
pub(crate) const RAIL_WORKERS_TOGGLE_SCOPE: &str = "chrome:rail-workers-toggle";
/// Debug selector of the collapsed rail numeric metrics tile.
pub(crate) const RAIL_METRICS_SELECTOR: &str = "chrome:rail-metrics";
/// Focus scope and debug selector of the collapsed rail `S` section toggle.
pub(crate) const RAIL_SESSIONS_TOGGLE_SCOPE: &str = "chrome:rail-sessions-toggle";
/// Height of the `8×15px` vertical brand mark in the title bar (`components.css`).
const BRAND_MARK_HEIGHT: f32 = 15.0;
/// Width of the centered `⌘K` command-palette entry (`components.css`).
const PALETTE_ENTRY_WIDTH: f32 = 320.0;
// TBD: components.md › Key / chord specifies 1×6px padding and a 2px bottom
// border; neither has a tokens.json width token.
/// Horizontal kbd chip padding in points.
const KBD_PAD_X: f32 = 6.0;
/// Bottom kbd chip border width in points.
const KBD_BOTTOM_BORDER: f32 = 2.0;

/// Title bar: global identity, centered `⌘K` search, sync/link state, and global `Add worker`.
pub(crate) fn title_bar(title: &TitleBarFrame, ui: &mut Ui) -> Div {
    let open_add_worker = ShellInput::Chrome(ChromeInput::OpenAddWorker);
    let add_worker_btn = styled_button(
        TITLE_ADD_WORKER_SCOPE,
        "Add worker",
        ButtonVariant::Secondary,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        let _delivery = view.emit(open_add_worker.clone(), cx);
    }));
    let left = div()
        .flex()
        .flex_row()
        .flex_1()
        .items_center()
        .gap(px(space::SP_2))
        .min_w(px(0.0))
        .child(
            div()
                .flex_none()
                .w(px(space::SP_2))
                .h(px(BRAND_MARK_HEIGHT))
                .rounded(px(layout::HAIRLINE))
                .bg(color::ACCENT),
        )
        .child(typed("lattice", typo::HEADING, color::FG));
    let right = div()
        .flex()
        .flex_row()
        .flex_1()
        .items_center()
        .justify_end()
        .gap(px(space::SP_3))
        .min_w(px(0.0))
        .children(title.link().map(|link| {
            hrow(space::SP_2)
                .child(glyph(link_glyph(link.mark())))
                .child(meta(link.label()).text_color(color::FG_MUTED))
        }))
        .child(add_worker_btn);
    hrow(space::SP_3)
        .flex_none()
        .h(px(layout::TITLE_HEIGHT))
        .px(px(space::SP_3))
        .bg(color::BG_1)
        .border_b(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .child(left)
        .child(command_palette_entry(ui))
        .child(right)
}

/// Centered `⌘K` command-palette entry in the global title bar (`components.css`).
/// TBD: wire `ChromeInput::OpenCommandPalette` once `lattice-deck-model` supports it.
fn command_palette_entry(_ui: &mut Ui) -> Stateful<Div> {
    let chip = div()
        .flex_none()
        .px(px(KBD_PAD_X))
        .py(px(layout::HAIRLINE))
        .rounded(px(radius::R_3))
        .bg(color::BG_2)
        .border(px(layout::HAIRLINE))
        .border_b(px(KBD_BOTTOM_BORDER))
        .border_color(color::LINE_STRONG)
        .child(typed("⌘K", typo::MONO_META, color::FG_MUTED));
    hrow(space::SP_2)
        .id(element_id(COMMAND_PALETTE_OPEN_SCOPE))
        .debug_selector(|| COMMAND_PALETTE_OPEN_SCOPE.to_string())
        .role(Role::Button)
        .aria_label("Search commands (not yet available)")
        .flex_none()
        .w(px(PALETTE_ENTRY_WIDTH))
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .bg(color::BG_2)
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE_STRONG)
        .child(
            body("Run command, jump to session or worker...", color::FG_DIM)
                .flex_1()
                .min_w(px(0.0))
                .truncate(),
        )
        .child(chip)
}

/// Status bar: always visible (FR-20); link glyph, FB status copy, fragments.
pub(crate) fn status_bar(
    title: &TitleBarFrame,
    fragments: &[ExtensionFragment],
    ui: &mut Ui,
) -> Div {
    hrow(space::SP_3)
        .flex_none()
        .h(px(layout::STATUS_HEIGHT))
        .px(px(space::SP_3))
        .overflow_hidden()
        .bg(color::BG_1)
        .border_t(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .children(title.link().map(|link| glyph(link_glyph(link.mark()))))
        .children(title.status_copy().map(meta))
        .child(div().flex_1())
        .children(
            fragments
                .iter()
                .map(|fragment| extension_fragment(fragment, ShellSurface::StatusBar, false, ui)),
        )
}

/// Worker rail: expanded or 52px 1-column collapsed mode (`00-frame.md`).
pub(crate) fn rail(frame: &ShellFrame, ui: &mut Ui) -> Div {
    let base = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(layout::RAIL_WIDTH))
        .py(px(space::SP_2))
        .gap(px(space::SP_1))
        .items_center()
        .bg(color::BG_1)
        .border_r(px(layout::HAIRLINE))
        .border_color(color::LINE);
    if ui.sidebar_collapsed {
        collapsed_rail(base, frame, ui)
    } else {
        expanded_rail(base, frame.workers(), ui)
    }
}

fn expanded_rail(base: Div, workers: &[WorkerRailEntry], ui: &mut Ui) -> Div {
    base.child(all_workers_entry(ui))
        .children(workers.iter().map(|entry| rail_entry(entry, ui)))
        .child(add_worker_entry(ui))
        .child(div().flex_1())
        .child(rail_bottom_divider())
        .child(sidebar_toggle_entry(ui))
        .child(settings_entry(ui))
}

fn collapsed_rail(base: Div, frame: &ShellFrame, ui: &mut Ui) -> Div {
    let workers = frame.workers();
    let mut rail = base.child(rail_section_toggle(
        RAIL_WORKERS_TOGGLE_SCOPE,
        "W",
        ui.rail_workers_compact,
        "Toggle workers section",
        ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.toggle_rail_workers_compact(cx);
        }),
        ui,
    ));
    if ui.rail_workers_compact {
        if let Some(active) = workers.iter().find(|entry| entry.active()) {
            rail = rail.child(rail_entry(active, ui));
        }
    } else {
        rail = rail
            .child(all_workers_entry(ui))
            .children(workers.iter().map(|entry| rail_entry(entry, ui)))
            .child(add_worker_entry(ui));
    }
    rail.child(rail_sep())
        .child(rail_metrics_tile(workers))
        .child(rail_sep())
        .child(rail_section_toggle(
            RAIL_SESSIONS_TOGGLE_SCOPE,
            "S",
            ui.rail_sessions_compact,
            "Toggle sessions section",
            ui.cx.listener(|view, _: &ClickEvent, _, cx| {
                view.toggle_rail_sessions_compact(cx);
            }),
            ui,
        ))
        .child(rail_sessions_list(frame, ui))
        .child(rail_bottom_divider())
        .child(sidebar_toggle_entry(ui))
        .child(settings_entry(ui))
}

fn rail_bottom_divider() -> Div {
    div()
        .flex_none()
        .w(px(space::SP_6))
        .h(px(layout::HAIRLINE))
        .bg(color::LINE)
}

fn rail_sep() -> Div {
    div()
        .flex_none()
        .w(px(space::SP_8))
        .h(px(layout::HAIRLINE))
        .bg(color::LINE_STRONG)
}

fn rail_section_toggle(
    scope: &'static str,
    title: &'static str,
    compact: bool,
    aria: &'static str,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ui: &mut Ui,
) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(scope, ui.cx);
    let caret = if compact { "▸" } else { "▾" };
    hrow(space::SP_1)
        .id(element_id(scope))
        .debug_selector(move || scope.to_owned())
        .role(Role::Button)
        .aria_label(aria)
        .track_focus(&focus)
        .focus(focus_ring)
        .flex_none()
        .w(px(row::ROW_KEY))
        .px(px(space::SP_1))
        .justify_between()
        .rounded(px(radius::R_3))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(on_click)
        .child(typed(title, typo::MONO_META, color::FG_DIM))
        .child(typed(caret, typo::MONO_META, color::FG_DIM))
}

fn rail_metrics_tile(workers: &[WorkerRailEntry]) -> Stateful<Div> {
    let active = workers.iter().find(|entry| entry.active());
    let status = active
        .map(|entry| link_glyph(entry.link().mark()))
        .unwrap_or_else(|| link_glyph(LinkMark::DimRing));
    let aria = active
        .map(|entry| format!("{} · CPU — · RAM —", entry.title()))
        .unwrap_or_else(|| "Worker metrics unavailable".to_owned());
    div()
        .id(element_id(RAIL_METRICS_SELECTOR))
        .debug_selector(|| RAIL_METRICS_SELECTOR.to_owned())
        .aria_label(aria)
        .flex()
        .flex_col()
        .flex_none()
        .w(px(row::ROW_KEY))
        .p(px(space::SP_1))
        .gap(px(space::SP_1 / 2.0))
        .items_center()
        .rounded(px(radius::R_6))
        .bg(color::BG_0)
        .border(px(HAIRLINE))
        .border_color(color::LINE)
        .child(hrow(space::SP_1).child(glyph(status)).child(meta("—")))
        .child(hrow(space::SP_1).child(glyph(status)).child(meta("—")))
}

fn rail_sessions_list(frame: &ShellFrame, ui: &mut Ui) -> Stateful<Div> {
    let mut list = div()
        .id(element_id("chrome:rail-sessions"))
        .debug_selector(|| "chrome:rail-sessions".to_owned())
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .items_center()
        .gap(px(space::SP_1))
        .overflow_y_scroll();
    let Some(worker) = frame
        .workers()
        .iter()
        .find(|entry| entry.active())
        .map(|entry| entry.id())
    else {
        return list;
    };
    let selected = frame.workspace().selected_session().map(|s| s.id());
    let ProjectsBody::Rows(rows) = describe_projects(
        frame.projects(),
        frame.projects_confirmed(),
        selected,
        frame.workspace(),
        |project_id| frame.session_create(project_id),
    ) else {
        return list;
    };
    for project in &rows {
        for session in &project.sessions {
            if !ui.rail_sessions_compact || session.selected {
                list = list.child(rail_session_tile(project, session, worker, ui));
            }
        }
    }
    list
}

fn rail_session_tile(
    project: &ProjectRowDesc,
    session: &ProjectSessionDesc,
    worker: &WorkerId,
    ui: &mut Ui,
) -> Stateful<Div> {
    let selector = format!("chrome:rail-session:{}", session.id);
    let scope = format!("chrome:rail-session-btn:{}", session.id);
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let selected = session.selected && ui.settings_mode.is_none();
    let select = ShellInput::Chrome(ChromeInput::SelectSession {
        worker: worker.clone(),
        session_id: session.id.clone(),
    });
    div()
        .id(element_id(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(rail_session_tile_aria(project, session))
        .aria_selected(selected)
        .track_focus(&focus)
        .focus(focus_ring)
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .gap(px(space::SP_1 / 2.0))
        .rounded(px(radius::R_6))
        .border(px(HAIRLINE))
        .bg(if selected { color::BG_3 } else { color::BG_0 })
        .border_color(if selected {
            color::LINE_STRONG
        } else {
            color::LINE
        })
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.close_settings(cx);
            let _delivery = view.emit(select.clone(), cx);
        }))
        .when(selected, |tile| tile.child(rail_selected_bar()))
        .child(typed(
            monogram(&session.title),
            typo::MONO_META,
            if selected { color::FG } else { color::FG_TERM },
        ))
        .child(rail_session_tile_sub(session))
}

fn rail_session_tile_aria(project: &ProjectRowDesc, session: &ProjectSessionDesc) -> String {
    format!(
        "Project: {} · Session: {} · {} tabs · {}",
        project.name,
        session.title,
        session.tab_count.unwrap_or(0),
        session.active_app.as_deref().unwrap_or("idle"),
    )
}

fn rail_session_tile_sub(session: &ProjectSessionDesc) -> Div {
    let state_glyph = session.state_glyph.unwrap_or(Glyph {
        shape: GlyphShape::Ring,
        hue: state::IDLE,
    });
    let app_mark = if session.is_terminal { ">_" } else { "◆" };
    hrow(space::SP_1)
        .child(glyph(state_glyph))
        .child(meta(app_mark))
}

fn rail_selected_bar() -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(space::SP_2))
        .bottom(px(space::SP_2))
        .w(px(focus::ROW_WIDTH))
        .bg(color::FG_MUTED)
}

/// Rail `◧` sidebar toggle button pinned above Settings (`00-frame.md`).
fn sidebar_toggle_entry(ui: &mut Ui) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(SIDEBAR_TOGGLE_SCOPE, ui.cx);
    let aria = if ui.sidebar_collapsed {
        "Expand worker panel"
    } else {
        "Collapse worker panel"
    };
    div()
        .id(element_id(SIDEBAR_TOGGLE_SCOPE))
        .debug_selector(|| SIDEBAR_TOGGLE_SCOPE.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .track_focus(&focus)
        .focus(focus_ring)
        .flex()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .border(px(HAIRLINE))
        .bg(color::BG_1)
        .border_color(color::LINE)
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.toggle_sidebar(cx);
        }))
        .child(body("◧", color::FG_MUTED))
}

/// Rail `∗` (all-workers) entry at the top of the worker rail (`components.md`).
/// Rail `∗` (all workers) entry (`00-frame.md`).
/// TBD: wire `ChromeInput::SelectAllWorkers` once `lattice-deck-model` supports it.
fn all_workers_entry(_ui: &mut Ui) -> Stateful<Div> {
    div()
        .id(element_id(ALL_WORKERS_SCOPE))
        .debug_selector(|| ALL_WORKERS_SCOPE.to_string())
        .role(Role::Button)
        .aria_label("All workers (not yet available)")
        .flex()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .border(px(HAIRLINE))
        .border_color(color::LINE)
        .bg(color::BG_1)
        .opacity(opacity::DISABLED_OPACITY)
        .child(body("∗", color::FG_MUTED))
}

/// Rail Settings (`gear`) button pinned to the bottom (`10-settings.md` ST-1, ST-2).
fn settings_entry(ui: &mut Ui) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(SETTINGS_OPEN_SCOPE, ui.cx);
    let selected = ui.settings_mode == Some(SettingsScope::Deck);
    div()
        .id(element_id(SETTINGS_OPEN_SCOPE))
        .debug_selector(|| SETTINGS_OPEN_SCOPE.to_string())
        .role(Role::Button)
        .aria_label("Settings")
        .aria_selected(selected)
        .track_focus(&focus)
        .focus(focus_ring)
        .relative()
        .flex()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .border(px(HAIRLINE))
        .bg(if selected { color::BG_2 } else { color::BG_1 })
        .border_color(if selected {
            color::LINE_STRONG
        } else {
            color::LINE
        })
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.toggle_deck_settings(cx);
        }))
        .when(selected, |entry| {
            entry.child(
                div()
                    .id(element_id("chrome:settings-selected"))
                    .debug_selector(|| "chrome:settings-selected".to_string())
                    .absolute()
                    .left_0()
                    .top(px(space::SP_2))
                    .bottom(px(space::SP_2))
                    .w(px(focus::ROW_WIDTH))
                    .bg(color::FG_MUTED),
            )
        })
        .child(body(
            "⚙",
            if selected { color::FG } else { color::FG_MUTED },
        ))
}

/// Rail `+` entry: opens the add-worker paste dialog (AW-2, FR-30).
fn add_worker_entry(ui: &mut Ui) -> Stateful<Div> {
    let open = ShellInput::Chrome(ChromeInput::OpenAddWorker);
    let focus = ui.inputs.tab_stop_handle(ADD_WORKER_OPEN_SCOPE, ui.cx);
    div()
        .id(element_id(ADD_WORKER_OPEN_SCOPE))
        .debug_selector(|| ADD_WORKER_OPEN_SCOPE.to_string())
        .role(Role::Button)
        .track_focus(&focus)
        .focus(focus_ring)
        .aria_label("Add worker")
        .flex()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Opening the dialog is device-local chrome (FR-9).
            let _delivery = view.emit(open.clone(), cx);
        }))
        .child(body("+", color::FG_MUTED))
}

/// One rail entry: monogram plus link glyph (FR-7). Selected: `bg/2`, 1px
/// `line/strong`, and the `focus/row`-wide left bar in `fg/muted`.
fn rail_entry(entry: &WorkerRailEntry, ui: &mut Ui) -> Stateful<Div> {
    let selector = format!("worker:{}", entry.id().as_str());
    let scope = format!("chrome:worker:{}", entry.id().as_str());
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let select = ShellInput::Chrome(ChromeInput::SelectWorker(entry.id().clone()));
    let selected = entry.active() && ui.settings_mode != Some(SettingsScope::Deck);
    div()
        .id(element_id(selector.clone()))
        .debug_selector(|| selector)
        .role(Role::Button)
        .aria_label(entry.title().to_owned())
        .aria_selected(selected)
        .track_focus(&focus)
        .focus(focus_ring)
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .gap(px(space::SP_1))
        .rounded(px(radius::R_6))
        .border(px(HAIRLINE))
        .bg(if selected { color::BG_2 } else { color::BG_1 })
        .border_color(if selected {
            color::LINE_STRONG
        } else {
            color::LINE
        })
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Worker selection is device-local chrome; no delivery to surface.
            view.close_settings(cx);
            let _delivery = view.emit(select.clone(), cx);
        }))
        .when(selected, |entry| {
            entry.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(space::SP_2))
                    .bottom(px(space::SP_2))
                    .w(px(focus::ROW_WIDTH))
                    .bg(color::FG_MUTED),
            )
        })
        .child(body(monogram(entry.title()), color::FG))
        .child(glyph(link_glyph(entry.link().mark())))
}

/// Base column of a side panel.
pub(crate) fn panel_column(width: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .min_h(px(0.0))
        .p(px(space::SP_2))
        .gap(px(space::SP_2))
        .bg(color::BG_1)
        .border_color(color::LINE)
}

/// Side panel with its section label and fragments, or its empty copy.
pub(crate) fn panel(
    name: &'static str,
    width: f32,
    fragments: &[ExtensionFragment],
    surface: ShellSurface,
    ui: &mut Ui,
) -> Div {
    let single_tools = surface == ShellSurface::Tools && fragments.len() == 1;
    let body = div()
        .id(element_id(format!("panel-scroll:{name}")))
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .when(single_tools, |el| el.gap(px(0.0)).overflow_hidden())
        .when(!single_tools, |el| {
            el.gap(px(space::SP_2)).overflow_y_scroll()
        })
        .children(
            fragments
                .iter()
                .map(|fragment| extension_fragment(fragment, surface, single_tools, ui)),
        );
    let column = if single_tools {
        panel_column(width).p(px(0.0)).gap(px(0.0)).child(body)
    } else {
        panel_column(width)
            .child(label(name).flex_none())
            .child(body)
    };
    match surface {
        ShellSurface::Tools => column.h_full().overflow_hidden().border_l(px(HAIRLINE)),
        _ => column.border_r(px(HAIRLINE)),
    }
}

/// One app-contributed fragment: its notice and its projected nodes.
pub(crate) fn extension_fragment(
    fragment: &ExtensionFragment,
    surface_kind: ShellSurface,
    fill: bool,
    ui: &mut Ui,
) -> Div {
    let target = SurfaceTarget {
        instance: fragment.instance().clone(),
        surface: surface_kind,
        placement: None,
        focused: false,
    };
    let nodes = describe_tree(fragment.nodes());
    div()
        .flex()
        .when(surface_kind == ShellSurface::StatusBar, |row| {
            row.flex_row().items_center()
        })
        .when(surface_kind != ShellSurface::StatusBar, |column| {
            column
                .flex_col()
                .w_full()
                .min_w(px(0.0))
                .gap(px(space::SP_1))
        })
        .when(fill, |el| el.flex_1().min_h(px(0.0)).overflow_hidden())
        .when(!fill, |el| el.flex_none())
        .children(fragment.notice().map(|value| {
            notice(
                &NoticeDesc::new(fragment.instance(), value),
                surface_kind,
                ui,
            )
        }))
        .child(if fill {
            pane_surface(&nodes, &target, ui)
        } else {
            surface(&nodes, &target, ui)
        })
}

/// Rail monogram: up to 2 uppercased characters from the worker title (`B1`, `G2`, `MM`).
pub(crate) fn monogram(title: &str) -> String {
    let parts: Vec<&str> = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect();
    let chars: Vec<char> = match parts.as_slice() {
        [first, second, ..] => [first.chars().next(), second.chars().next()]
            .into_iter()
            .flatten()
            .collect(),
        [single] => single.chars().take(2).collect(),
        [] => Vec::new(),
    };
    if chars.is_empty() {
        "?".to_owned()
    } else {
        chars.into_iter().flat_map(char::to_uppercase).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monogram_supports_two_letter_monograms_and_fallback() {
        assert_eq!(monogram("b1"), "B1");
        assert_eq!(monogram("my-mac"), "MM");
        assert_eq!(monogram("a"), "A");
        assert_eq!(monogram(""), "?");
    }
}
