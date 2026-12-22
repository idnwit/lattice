//! The overlay stack at the bottom right of a pane: the clipboard notice above
//! the new-rows button (TO-1, TO-5).

use gpui::{
    ClickEvent, Div, InteractiveElement, MouseButton, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};
use lattice_deck_model::LinkMark;

use crate::describe::glyph::link_glyph;
use crate::describe::overlay::{copied_label, new_rows_label};
use crate::describe::pane::{PaneBody, PaneDesc};
use crate::describe::tree::{NodeDesc, NodeKind};
use crate::render::Ui;
use crate::render::style::{body, element_id, glyph, hrow};
use crate::render::tree::SurfaceTarget;
use crate::tokens::{color, layout::HAIRLINE, radius, row, space};
use crate::view::terminal_state::TerminalInputTarget;

/// The overlays of one pane; `None` when it has none to show.
pub(crate) fn pane_overlays(
    desc: &PaneDesc,
    worker_title: &str,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> Option<Div> {
    let notice = ui
        .inputs
        .overlays
        .copied(&desc.id, &desc.instance)
        .map(|characters| notice_box(&desc.id, copied_label(worker_title, characters)));
    let buttons: Vec<_> = match &desc.body {
        PaneBody::Tree(nodes) => nodes
            .iter()
            .flat_map(scrolled_terminals)
            .map(|(node, rows)| new_rows_button(&desc.id, node, rows, target, ui))
            .collect(),
        PaneBody::Placeholder { .. } => Vec::new(),
    };
    if notice.is_none() && buttons.is_empty() {
        return None;
    }
    Some(
        div()
            .absolute()
            .right(px(space::SP_4))
            .bottom(px(space::SP_4))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(space::SP_2))
            .children(notice)
            .children(buttons),
    )
}

/// Terminal nodes with rows below the shown ones, with their count.
fn scrolled_terminals(node: &NodeDesc) -> Vec<(&NodeDesc, u32)> {
    match &node.kind {
        NodeKind::Terminal(terminal) => terminal
            .viewport
            .as_ref()
            .filter(|viewport| viewport.new_rows > 0)
            .map(|viewport| (node, viewport.new_rows))
            .into_iter()
            .collect(),
        NodeKind::Stack { children, .. } => children.iter().flat_map(scrolled_terminals).collect(),
        _ => Vec::new(),
    }
}

fn overlay_box() -> Div {
    hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .bg(color::BG_2)
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_3))
}

/// No listener and no occlusion, so the pointer passes through (TO-10).
fn notice_box(placement: &str, text: String) -> Stateful<Div> {
    let selector = format!("clipboard-notice:{placement}");
    overlay_box()
        .id(element_id(selector.clone()))
        .debug_selector(|| selector)
        .role(Role::Status)
        .aria_label(text.clone())
        .child(glyph(link_glyph(LinkMark::FilledDot)))
        .child(body(text, color::FG))
}

/// Not a focus stop (TO-12); it takes the press from the terminal (TO-4).
fn new_rows_button(
    placement: &str,
    node: &NodeDesc,
    rows: u32,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> Stateful<Div> {
    let selector = format!("new-rows:{placement}:{}", node.key);
    let label = new_rows_label(rows);
    let input = TerminalInputTarget {
        scope: target.scope(node),
        instance: target.instance.clone(),
        surface: target.surface,
        key: node.key.clone(),
        placement: target.placement.clone(),
    };
    overlay_box()
        .id(element_id(selector.clone()))
        .debug_selector(|| selector)
        .role(Role::Button)
        .aria_label(label.clone())
        .cursor_pointer()
        .block_mouse_except_scroll()
        .hover(|style| style.bg(color::BG_3))
        .active(|style| style.bg(color::BG_4))
        // Keeps the focused terminal focused through the click.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, window, cx| {
            view.press_new_rows(&input, window, cx);
        }))
        .child(body(label, color::FG))
}
