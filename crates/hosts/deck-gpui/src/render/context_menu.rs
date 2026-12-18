//! Right-click context menu for tabs, sessions, and projects (`components.md › Context menu`).

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, Role, Size, Stateful, StatefulInteractiveElement, Styled, div, point, px,
};
use lattice_deck_model::{ChromeInput, DestructiveTarget, RenameTarget, ShellInput};

use crate::describe::glyph::failed_glyph;
use crate::render::Ui;
use crate::render::style::{body, body_weight, element_id, glyph, hrow, overlay_shadow};
use crate::tokens::{color, layout, radius, row, space, state, tint};

/// Debug selector of the context-menu backdrop.
pub(crate) const CONTEXT_MENU_BACKDROP_SELECTOR: &str = "chrome:context-menu-backdrop";
/// Debug selector of the context-menu surface.
pub(crate) const CONTEXT_MENU_SELECTOR: &str = "chrome:context-menu";
/// Debug selector of the `Rename` menu item.
pub(crate) const CONTEXT_MENU_RENAME_SELECTOR: &str = "chrome:context-menu-rename";
/// Debug selector of the destructive `Close` / `Kill session` / `Delete` menu item.
pub(crate) const CONTEXT_MENU_DESTRUCTIVE_SELECTOR: &str = "chrome:context-menu-destructive";

/// Target object of an open utility context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContextMenuTarget {
    /// Tab row utility menu (`Rename`, `Close`).
    Tab { id: String, title: String },
    /// Session row utility menu (`Rename`, `Kill session`).
    Session { id: String, title: String },
    /// Project row utility menu (`Rename`, `Delete`).
    Project { id: String, title: String },
}

impl ContextMenuTarget {
    fn title(&self) -> &str {
        match self {
            Self::Tab { title, .. } | Self::Session { title, .. } | Self::Project { title, .. } => {
                title
            }
        }
    }

    fn destructive_label(&self) -> &'static str {
        match self {
            Self::Tab { .. } => "Close",
            Self::Session { .. } => "Kill session",
            Self::Project { .. } => "Delete",
        }
    }

    fn rename_target(&self) -> RenameTarget {
        match self {
            Self::Tab { id, .. } => RenameTarget::Tab { id: id.clone() },
            Self::Session { id, .. } => RenameTarget::Session { id: id.clone() },
            Self::Project { id, .. } => RenameTarget::Project { id: id.clone() },
        }
    }

    fn destructive_target(&self) -> DestructiveTarget {
        match self {
            Self::Tab { id, .. } => DestructiveTarget::Tab { id: id.clone() },
            Self::Session { id, .. } => DestructiveTarget::Session { id: id.clone() },
            Self::Project { id, .. } => DestructiveTarget::Project { id: id.clone() },
        }
    }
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
    let focus = ui
        .inputs
        .focus_handle(CONTEXT_MENU_BACKDROP_SELECTOR, ui.cx);
    let viewport = ui.window.viewport_size();
    Some(
        div()
            .id(element_id(CONTEXT_MENU_BACKDROP_SELECTOR))
            .debug_selector(|| CONTEXT_MENU_BACKDROP_SELECTOR.to_string())
            .track_focus(&focus)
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
            .child(menu_surface(menu, viewport, ui)),
    )
}

fn menu_surface(menu: &ContextMenu, viewport: Size<Pixels>, ui: &mut Ui) -> Stateful<Div> {
    let position = clamp_menu_position(menu.position, viewport);
    let heading = menu.target.title().to_owned();
    div()
        .id(element_id(CONTEXT_MENU_SELECTOR))
        .debug_selector(|| CONTEXT_MENU_SELECTOR.to_string())
        .role(Role::Menu)
        .absolute()
        .left(position.x)
        .top(position.y)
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
                .child(body_weight(heading, color::FG_MUTED, 600)),
        )
        .child(rename_menu_item(&menu.target, ui))
        .child(div().flex_none().h(px(layout::HAIRLINE)).bg(color::LINE))
        .child(destructive_menu_item(&menu.target, ui))
}

fn clamp_menu_position(position: Point<Pixels>, viewport: Size<Pixels>) -> Point<Pixels> {
    let w = layout::PANEL_WORKER.max(260.0);
    let h = 112.0;
    let pad = space::SP_2;
    let max_x = (viewport.width.as_f32() - w - pad).max(pad);
    let max_y = (viewport.height.as_f32() - h - pad).max(pad);
    point(
        px(position.x.as_f32().clamp(pad, max_x)),
        px(position.y.as_f32().clamp(pad, max_y)),
    )
}

fn rename_menu_item(target: &ContextMenuTarget, ui: &mut Ui) -> Stateful<Div> {
    let open = ShellInput::Chrome(ChromeInput::OpenRename(target.rename_target()));
    hrow(space::SP_2)
        .id(element_id(CONTEXT_MENU_RENAME_SELECTOR))
        .debug_selector(|| CONTEXT_MENU_RENAME_SELECTOR.to_string())
        .role(Role::MenuItem)
        .aria_label("Rename")
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.close_context_menu(cx);
            let _delivery = view.emit(open.clone(), cx);
        }))
        .child(body("Rename", color::FG))
}

fn destructive_menu_item(target: &ContextMenuTarget, ui: &mut Ui) -> Stateful<Div> {
    let title = target.destructive_label();
    let open = ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(
        target.destructive_target(),
    ));
    hrow(space::SP_2)
        .id(element_id(CONTEXT_MENU_DESTRUCTIVE_SELECTOR))
        .debug_selector(|| CONTEXT_MENU_DESTRUCTIVE_SELECTOR.to_string())
        .role(Role::MenuItem)
        .aria_label(title)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .bg(tint::DANGER_BG)
        .border(px(layout::HAIRLINE))
        .border_color(tint::DANGER_BORDER)
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.close_context_menu(cx);
            let _delivery = view.emit(open.clone(), cx);
        }))
        .child(glyph(failed_glyph()))
        .child(body(title, state::ERROR))
}
