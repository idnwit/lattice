//! Frame chrome: title bar, worker rail, panels, and status bar.

use gpui::{
    ClickEvent, Div, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    ChromeInput, ExtensionFragment, ShellInput, ShellSurface, TitleBarFrame, WorkerRailEntry,
};

use crate::describe::glyph::link_glyph;
use crate::describe::notice::NoticeDesc;
use crate::describe::tree::describe_tree;
use crate::render::Ui;
use crate::render::pane::notice;
use crate::render::style::{
    HAIRLINE, body, element_id, focus_ring, glyph, hrow, label, meta, typed,
};
use crate::render::tree::{SurfaceTarget, surface};
use crate::tokens::{color, focus, radius, row, space, typo};

/// Focus scope and debug selector of the rail `+` entry.
pub(crate) const ADD_WORKER_OPEN_SCOPE: &str = "chrome:add-worker-open";

/// Title bar: global identity and the active worker's link (FR-20 region map).
pub(crate) fn title_bar(title: &TitleBarFrame) -> Div {
    hrow(space::SP_3)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .bg(color::BG_1)
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        // TBD: which identity copy does the title bar show? `lattice` and
        // `/ <worker>` are interim copy carried over from `lattice-deck-ui`.
        .child(typed("lattice", typo::MONO_UI, color::FG))
        .child(meta(format!("/ {}", title.worker_title())))
        .child(div().flex_1())
        .children(title.link().map(|link| {
            hrow(space::SP_2)
                .child(glyph(link_glyph(link.mark())))
                .child(meta(link.label()).text_color(color::FG_MUTED))
        }))
}

/// Status bar: always visible (FR-20); link glyph, FB status copy, fragments.
pub(crate) fn status_bar(
    title: &TitleBarFrame,
    fragments: &[ExtensionFragment],
    ui: &mut Ui,
) -> Div {
    hrow(space::SP_3)
        .flex_none()
        .h(px(row::ROW_XS))
        .px(px(space::SP_3))
        .overflow_hidden()
        .bg(color::BG_1)
        .border_t(px(HAIRLINE))
        .border_color(color::LINE)
        .children(title.link().map(|link| glyph(link_glyph(link.mark()))))
        .child(meta(title.status_copy().unwrap_or_default()))
        .child(meta(fragment_count(fragments.len())))
        .child(div().flex_1())
        .children(
            fragments
                .iter()
                .map(|fragment| extension_fragment(fragment, ShellSurface::StatusBar, ui)),
        )
}

/// Worker rail: one entry per worker; the active one carries the selected look (FR-3).
pub(crate) fn rail(workers: &[WorkerRailEntry], ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(row::ROW_TOUCH + space::SP_2))
        .py(px(space::SP_2))
        .gap(px(space::SP_1))
        .items_center()
        .bg(color::BG_1)
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .children(workers.iter().map(|entry| rail_entry(entry, ui)))
        .child(add_worker_entry(ui))
}

/// Rail `+` entry: opens the add-worker paste dialog (AW-2, FR-30).
fn add_worker_entry(ui: &mut Ui) -> Stateful<Div> {
    let open = ShellInput::Chrome(ChromeInput::OpenAddWorker);
    let focus = ui.inputs.tab_stop_handle(ADD_WORKER_OPEN_SCOPE, ui.cx);
    div()
        .id(element_id(ADD_WORKER_OPEN_SCOPE))
        .debug_selector(|| ADD_WORKER_OPEN_SCOPE.to_string())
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
    let select = ShellInput::Chrome(ChromeInput::SelectWorker(entry.id().clone()));
    let selected = entry.active();
    div()
        .id(element_id(selector.clone()))
        .debug_selector(|| selector)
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

/// Rail monogram: the first character of the title, uppercased.
///
/// TBD: components.md shows 2-letter monograms (`B1`, `MM`) but no rule
/// derives them from a worker title.
pub(crate) fn monogram(title: &str) -> String {
    title
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |first| first.to_uppercase().to_string())
}

/// `1 fragment`, `2 fragments`.
///
/// TBD: does the status bar show a fragment count, and with which copy? No
/// spec owns it; it is interim copy carried over from `lattice-deck-ui`.
pub(crate) fn fragment_count(count: usize) -> String {
    match count {
        1 => "1 fragment".to_owned(),
        count => format!("{count} fragments"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragment_count_is_singular_only_for_one() {
        assert_eq!(fragment_count(0), "0 fragments");
        assert_eq!(fragment_count(1), "1 fragment");
        assert_eq!(fragment_count(2), "2 fragments");
    }

    #[test]
    fn monogram_is_the_uppercased_first_character() {
        assert_eq!(monogram("b1"), "B");
        assert_eq!(monogram(""), "?");
    }
}
