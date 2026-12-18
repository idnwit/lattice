//! Frame chrome: title bar, worker rail, panels, and status bar.

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    ChromeInput, ExtensionFragment, ShellInput, ShellSurface, TitleBarFrame, WorkerRailEntry,
};

use crate::describe::glyph::link_glyph;
use crate::describe::notice::NoticeDesc;
use crate::describe::tree::describe_tree;
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::pane::notice;
use crate::render::style::{body, element_id, focus_ring, glyph, hrow, label, meta, typed};
use crate::render::tree::{SurfaceTarget, surface};
use crate::tokens::{
    color, focus,
    layout::{self, HAIRLINE},
    opacity, radius, row, space, typo,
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
                .map(|fragment| extension_fragment(fragment, ShellSurface::StatusBar, ui)),
        )
}

/// Worker rail: `∗` (all-workers) at top, worker entries, `+`, bottom divider + Settings.
pub(crate) fn rail(workers: &[WorkerRailEntry], ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(layout::RAIL_WIDTH))
        .py(px(space::SP_2))
        .gap(px(space::SP_1))
        .items_center()
        .bg(color::BG_1)
        .border_r(px(layout::HAIRLINE))
        .border_color(color::LINE)
        .child(all_workers_entry(ui))
        .children(workers.iter().map(|entry| rail_entry(entry, ui)))
        .child(add_worker_entry(ui))
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .w(px(space::SP_6))
                .h(px(layout::HAIRLINE))
                .bg(color::LINE),
        )
        .child(settings_entry(ui))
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
    let selected = ui.settings_open;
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
            view.toggle_settings(cx);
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
    let selected = entry.active() && !ui.settings_open;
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
        .p(px(space::SP_3))
        .gap(px(space::SP_3))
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
    let column = panel_column(width).child(label(name)).children(
        fragments
            .iter()
            .map(|fragment| extension_fragment(fragment, surface, ui)),
    );
    match surface {
        ShellSurface::Tools => column.border_l(px(HAIRLINE)),
        _ => column.border_r(px(HAIRLINE)),
    }
}

/// One app-contributed fragment: its notice and its projected nodes.
pub(crate) fn extension_fragment(
    fragment: &ExtensionFragment,
    surface_kind: ShellSurface,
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
            column.flex_col()
        })
        .flex_none()
        .children(fragment.notice().map(|value| {
            notice(
                &NoticeDesc::new(fragment.instance(), value),
                surface_kind,
                ui,
            )
        }))
        .child(surface(&nodes, &target, ui))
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
