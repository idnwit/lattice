//! Right-click context menu for tabs, sessions, and projects (`components.md › Context menu`).

use gpui::{
    Div, InteractiveElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels,
    Point, Role, Stateful, StatefulInteractiveElement, Styled, div, px,
};

use crate::describe::glyph::failed_glyph;
use crate::render::Ui;
use crate::render::style::{body, element_id, glyph, hrow, label, meta, overlay_shadow, typed};
use crate::tokens::{color, layout, opacity, radius, row, space, state, tint, typo};

/// Debug selector of the context-menu backdrop.
pub(crate) const CONTEXT_MENU_BACKDROP_SELECTOR: &str = "chrome:context-menu-backdrop";
/// Debug selector of the context-menu surface.
pub(crate) const CONTEXT_MENU_SELECTOR: &str = "chrome:context-menu";
/// Debug selector of the `Rename` menu item.
pub(crate) const CONTEXT_MENU_RENAME_SELECTOR: &str = "chrome:context-menu-rename";
/// Debug selector of the destructive `Close` / `Kill` / `Delete` menu item.
pub(crate) const CONTEXT_MENU_DESTRUCTIVE_SELECTOR: &str = "chrome:context-menu-destructive";

/// Disabled reason for items not yet backed by a `ChromeInput` / worker RPC.
const AWAITING_WORKER_RPC: &str = "awaiting worker RPC";

/// Target object of an open utility context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContextMenuTarget {
    /// Tab row utility menu (`Rename`, `Close`).
    Tab { title: String },
    /// Session row utility menu (`Rename`, `Kill session`).
    Session { title: String },
    /// Project row utility menu (`Rename`, `Delete`).
    Project { title: String },
}

/// Device-local open context menu state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContextMenu {
    /// Target row.
    pub(crate) target: ContextMenuTarget,
    /// Window coordinates where the menu was opened.
    pub(crate) position: Point<Pixels>,
}

/// Context-menu overlay, or nothing when closed.
pub(crate) fn overlay(ui: &mut Ui) -> Option<Stateful<Div>> {
    let menu = ui.context_menu?;
    Some(
        div()
            .id(element_id(CONTEXT_MENU_BACKDROP_SELECTOR))
            .debug_selector(|| CONTEXT_MENU_BACKDROP_SELECTOR.to_string())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                ui.cx.listener(|view, _: &MouseDownEvent, _, cx| {
                    view.close_context_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                ui.cx.listener(|view, _: &MouseDownEvent, _, cx| {
                    view.close_context_menu(cx);
                }),
            )
            .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    view.close_context_menu(cx);
                    cx.stop_propagation();
                }
            }))
            .child(menu_surface(menu)),
    )
}

fn menu_surface(menu: &ContextMenu) -> Stateful<Div> {
    let (heading, destructive_label) = match &menu.target {
        ContextMenuTarget::Tab { title } => (title.as_str(), "Close"),
        ContextMenuTarget::Session { title } => (title.as_str(), "Kill session"),
        ContextMenuTarget::Project { title } => (title.as_str(), "Delete"),
    };
    div()
        .id(element_id(CONTEXT_MENU_SELECTOR))
        .debug_selector(|| CONTEXT_MENU_SELECTOR.to_string())
        .role(Role::Menu)
        .absolute()
        .left(menu.position.x)
        .top(menu.position.y)
        .min_w(px(layout::PANEL_WORKER))
        .p(px(space::SP_1))
        .flex()
        .flex_col()
        .gap(px(space::SP_1))
        .bg(color::BG_1)
        .border(px(layout::HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .shadow(overlay_shadow())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(space::SP_2))
                .py(px(space::SP_1))
                .child(label(heading.to_owned())),
        )
        .child(disabled_menu_item(CONTEXT_MENU_RENAME_SELECTOR, "Rename"))
        .child(div().flex_none().h(px(layout::HAIRLINE)).bg(color::LINE))
        .child(disabled_destructive_item(
            CONTEXT_MENU_DESTRUCTIVE_SELECTOR,
            destructive_label,
        ))
}

fn disabled_menu_item(selector: &'static str, title: &'static str) -> Stateful<Div> {
    hrow(space::SP_2)
        .id(element_id(selector))
        .debug_selector(move || selector.to_string())
        .role(Role::MenuItem)
        .aria_label(format!("{title} · {AWAITING_WORKER_RPC}"))
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .opacity(opacity::DISABLED_OPACITY)
        .child(body(title, color::FG))
        .child(div().flex_1())
        .child(meta(AWAITING_WORKER_RPC))
}

fn disabled_destructive_item(selector: &'static str, title: &'static str) -> Stateful<Div> {
    hrow(space::SP_2)
        .id(element_id(selector))
        .debug_selector(move || selector.to_string())
        .role(Role::MenuItem)
        .aria_label(format!("{title} · {AWAITING_WORKER_RPC}"))
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .bg(tint::DANGER_BG)
        .border(px(layout::HAIRLINE))
        .border_color(tint::DANGER_BORDER)
        .opacity(opacity::DISABLED_OPACITY)
        .child(glyph(failed_glyph()))
        .child(typed(title, typo::BODY, state::ERROR))
        .child(div().flex_1())
        .child(meta(AWAITING_WORKER_RPC))
}
