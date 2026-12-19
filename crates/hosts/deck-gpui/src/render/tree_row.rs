//! Native file-tree row, legacy panel row, and compact tools header button.

use gpui::{
    Div, InteractiveElement, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_input_events::InputEvent;
use lattice_view_tree::TreeRowKind;

use crate::describe::tree::{NodeDesc, TreeRowDesc};
use crate::render::Ui;
use crate::render::style::{element_id, focus_ring, meta, typed};
use crate::render::tree::{SurfaceTarget, attach_press_click, surface_name};
use crate::tokens::{color, focus, opacity, radius, row, space, tint, typo};

/// Sharp `focus/row` left accent bar rendered inside focused rows.
fn focus_bar() -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(focus::ROW_WIDTH))
        .bg(color::ACCENT)
}

/// Computes the pixel indent for a `TreeRow` depth level.
fn tree_row_indent(depth: u8) -> f32 {
    space::SP_2 + (depth.min(16) as f32) * space::SP_3
}

/// Leading disclosure caret for directories; empty slot for files/symlinks.
fn tree_row_glyph(kind: TreeRowKind) -> Div {
    let caret = match kind {
        TreeRowKind::Dir { expanded: true } => Some("▾"),
        TreeRowKind::Dir { expanded: false } => Some("▸"),
        TreeRowKind::File | TreeRowKind::Symlink => None,
    };
    div()
        .flex()
        .flex_none()
        .w(px(space::SP_3))
        .items_center()
        .justify_center()
        .children(caret.map(|mark| typed(mark, typo::MONO_UI, color::FG_MUTED)))
}

/// Resolves the foreground hue for a `TreeRow` label.
fn tree_row_label_color(row: &TreeRowDesc) -> gpui::Rgba {
    if row.selected || matches!(row.kind, TreeRowKind::Dir { .. }) {
        color::FG
    } else if matches!(row.kind, TreeRowKind::Symlink) || row.label.starts_with('.') {
        color::FG_MUTED
    } else {
        color::FG_TERM
    }
}

/// Native `Widget::TreeRow` renderer with sharp `r/0` edges and `focus/row` bar.
pub(crate) fn tree_row(
    desc: &NodeDesc,
    row_desc: &TreeRowDesc,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> Stateful<Div> {
    let selector = format!("{}:{}", surface_name(target.surface), desc.key);
    let label_selector = format!("{selector}:label");
    let scope = target.scope(desc);
    let press = target.input(&desc.key, InputEvent::Press);
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let focused = row_desc.enabled && focus.is_focused(ui.window);
    let label = SharedString::from(row_desc.label.clone());
    let base = div()
        .id(element_id(scope))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(row_desc.selected)
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .w_full()
        .min_w(px(0.0))
        .h(px(row::ROW_XS))
        .pl(px(tree_row_indent(row_desc.depth)))
        .pr(px(space::SP_2))
        .gap(px(space::SP_1))
        .rounded(px(radius::R_0))
        .when(row_desc.selected, |el| el.bg(color::BG_3))
        .when(!row_desc.selected && row_desc.enabled, |el| {
            el.hover(|style| style.bg(color::BG_2))
                .active(|style| style.bg(color::BG_4))
        })
        .when(focused, |el| el.child(focus_bar()))
        .child(tree_row_glyph(row_desc.kind))
        .child(
            typed(label, typo::MONO_UI, tree_row_label_color(row_desc))
                .debug_selector(move || label_selector.clone())
                .flex_1()
                .min_w(px(0.0))
                .truncate(),
        )
        .when(row_desc.dirty, |el| {
            el.child(typed("●", typo::MONO_META, tint::DIFF_MODIFIED).flex_none())
        })
        .when(matches!(row_desc.kind, TreeRowKind::Symlink), |el| {
            el.child(meta("@").flex_none())
        });
    let styled = if row_desc.enabled {
        base.track_focus(&focus).cursor_pointer()
    } else {
        base.opacity(opacity::DISABLED_OPACITY)
    };
    attach_press_click(styled, row_desc.enabled, press, ui)
}

/// Legacy button row used inside `Tools` or `WorkerPanel`.
pub(crate) fn panel_row_button(
    scope: impl Into<SharedString>,
    selector: impl Into<SharedString>,
    label: impl Into<SharedString>,
    enabled: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let scope: SharedString = scope.into();
    let selector: SharedString = selector.into();
    let label: SharedString = label.into();
    let focus = ui.inputs.tab_stop_handle(scope.as_ref(), ui.cx);
    let focused = enabled && focus.is_focused(ui.window);
    let hue = if enabled {
        color::FG_TERM
    } else {
        color::FG_MUTED
    };
    let row_el = div()
        .id(element_id(scope))
        .debug_selector(move || selector.to_string())
        .role(Role::Button)
        .aria_label(label.clone())
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .flex_none()
        .w_full()
        .min_w(px(0.0))
        .h(px(row::ROW_XS))
        .px(px(space::SP_2))
        .rounded(px(radius::R_0))
        .when(focused, |el| el.child(focus_bar()))
        .child(typed(label, typo::MONO_UI, hue).min_w(px(0.0)).truncate());
    if enabled {
        row_el
            .track_focus(&focus)
            .cursor_pointer()
            .hover(|style| style.bg(color::BG_2))
            .active(|style| style.bg(color::BG_4))
    } else {
        row_el.opacity(opacity::DISABLED_OPACITY)
    }
}

/// Compact square ghost icon button for the `Tools` header refresh action (`↻`).
pub(crate) fn compact_refresh_button(
    scope: impl Into<SharedString>,
    selector: impl Into<SharedString>,
    label: impl Into<SharedString>,
    enabled: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let scope: SharedString = scope.into();
    let selector: SharedString = selector.into();
    let label: SharedString = label.into();
    let focus = ui.inputs.tab_stop_handle(scope.as_ref(), ui.cx);
    let base = div()
        .id(element_id(scope))
        .debug_selector(move || selector.to_string())
        .role(Role::Button)
        .aria_label("Refresh")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(row::ROW_XS))
        .rounded(px(radius::R_3))
        .child(typed(label, typo::MONO_UI, color::FG_MUTED));
    if enabled {
        base.track_focus(&focus)
            .focus(focus_ring)
            .cursor_pointer()
            .hover(|style| style.bg(color::BG_2))
            .active(|style| style.bg(color::BG_4))
    } else {
        base.opacity(opacity::DISABLED_OPACITY)
    }
}
