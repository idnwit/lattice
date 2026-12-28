//! Right-click context menu for tabs, sessions, and projects (`components.md › Context menu`).

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, ClickEvent, Div, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Role, Size, Stateful, StatefulInteractiveElement,
    Styled, div, point, px,
};
use lattice_deck_model::{
    ChromeInput, DestructiveTarget, RenameTarget, SessionFrame, ShellFrame, ShellInput,
};

use crate::describe::glyph::failed_glyph;
use crate::render::Ui;
use crate::render::style::{body, body_weight, element_id, glyph, hrow, meta, overlay_shadow};
use crate::shortcuts::{Action, Platform};
use crate::tokens::{color, layout, radius, row, space, state, tint};
use crate::view::overlays::active_worker;
use crate::view::windows::{session_move, tab_move};

/// Debug selector of the context-menu backdrop.
pub(crate) const CONTEXT_MENU_BACKDROP_SELECTOR: &str = "chrome:context-menu-backdrop";
/// Debug selector of the context-menu surface.
pub(crate) const CONTEXT_MENU_SELECTOR: &str = "chrome:context-menu";
/// Debug selector of the `Rename` menu item.
pub(crate) const CONTEXT_MENU_RENAME_SELECTOR: &str = "chrome:context-menu-rename";
/// Debug selector of the `Open in new window` / `Bring back` menu item.
pub(crate) const CONTEXT_MENU_WINDOW_SELECTOR: &str = "chrome:context-menu-window";
/// Debug selector of the destructive `Close` / `Kill session` / `Delete` menu item.
pub(crate) const CONTEXT_MENU_DESTRUCTIVE_SELECTOR: &str = "chrome:context-menu-destructive";

/// Debug selector of the tab menu's destructive `Force kill` item (WS-59).
pub(crate) const CONTEXT_MENU_FORCE_KILL_SELECTOR: &str = "chrome:context-menu-force-kill";

/// Target object of an open utility context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContextMenuTarget {
    /// Tab row utility menu (`Rename`, window item, `Close`, `Force kill`).
    Tab { id: String, title: String },
    /// Session row utility menu (`Rename`, window item, `Kill session`).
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
pub(crate) fn overlay(frame: &ShellFrame, ui: &mut Ui) -> Option<Stateful<Div>> {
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
            .child(menu_surface(menu, frame, viewport, ui)),
    )
}

fn menu_surface(
    menu: &ContextMenu,
    frame: &ShellFrame,
    viewport: Size<Pixels>,
    ui: &mut Ui,
) -> Stateful<Div> {
    let position = clamp_menu_position(menu.position, viewport, &menu.target);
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
        .children(menu_items(&menu.target, frame, ui))
}

/// The items below the heading; the destructive item is always last, after a
/// separator (`components.md › Context menu`, WS-59).
fn menu_items(target: &ContextMenuTarget, frame: &ShellFrame, ui: &mut Ui) -> Vec<AnyElement> {
    let rename = ShellInput::Chrome(ChromeInput::OpenRename(target.rename_target()));
    let rename = MenuItem::plain(CONTEXT_MENU_RENAME_SELECTOR, "Rename", rename);
    let confirm = |target| ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(target));
    let removal = MenuItem::plain(
        CONTEXT_MENU_DESTRUCTIVE_SELECTOR,
        target.destructive_label(),
        confirm(target.destructive_target()),
    );
    let mut items = vec![menu_item(rename, ui).into_any_element()];
    items.extend(window_item(target, frame).map(|item| menu_item(item, ui).into_any_element()));
    let last = if let ContextMenuTarget::Tab { id, .. } = target {
        items.push(separator().into_any_element());
        items.push(menu_item(removal, ui).into_any_element());
        let kill = DestructiveTarget::TabKill { id: id.clone() };
        let platform = Platform::from_mac(ui.macos);
        let chord = (ui.keys.shortcuts)
            .chord(Action::ForceKillTab, platform)
            .label(platform);
        MenuItem {
            chord: Some(chord),
            ..MenuItem::plain(
                CONTEXT_MENU_FORCE_KILL_SELECTOR,
                "Force kill",
                confirm(kill),
            )
        }
    } else {
        removal
    };
    items.push(separator().into_any_element());
    items.push(
        menu_item(
            MenuItem {
                danger: true,
                ..last
            },
            ui,
        )
        .into_any_element(),
    );
    items
}

/// `Open in new window`, or `Bring back` while another window shows the
/// target (WN-15). A project has no window.
fn window_item(target: &ContextMenuTarget, frame: &ShellFrame) -> Option<MenuItem> {
    let worker = active_worker(frame)?;
    let mut sessions = frame.workspace().sessions().iter();
    let input = match target {
        ContextMenuTarget::Tab { id, .. } => {
            let mut tabs = sessions.flat_map(SessionFrame::tabs);
            tab_move(worker, tabs.find(|tab| tab.id() == id)?)
        }
        ContextMenuTarget::Session { id, .. } => {
            session_move(worker, sessions.find(|session| session.id() == id)?)
        }
        ContextMenuTarget::Project { .. } => return None,
    };
    let label = match input {
        ChromeInput::BringBack(_) => "Bring back",
        _ => "Open in new window",
    };
    let input = ShellInput::Chrome(input);
    Some(MenuItem::plain(CONTEXT_MENU_WINDOW_SELECTOR, label, input))
}

fn separator() -> Div {
    div().flex_none().h(px(layout::HAIRLINE)).bg(color::LINE)
}

fn clamp_menu_position(
    position: Point<Pixels>,
    viewport: Size<Pixels>,
    target: &ContextMenuTarget,
) -> Point<Pixels> {
    let w = layout::PANEL_WORKER.max(260.0);
    // On top of the project menu, the session menu has the window item, and
    // the tab menu also has one more row with its separator.
    let window_item = row::ROW_SM + space::SP_1;
    let extra = match target {
        ContextMenuTarget::Project { .. } => 0.0,
        ContextMenuTarget::Session { .. } => window_item,
        ContextMenuTarget::Tab { .. } => window_item * 2.0 + layout::HAIRLINE + space::SP_1,
    };
    let h = 112.0 + extra;
    let pad = space::SP_2;
    let max_x = (viewport.width.as_f32() - w - pad).max(pad);
    let max_y = (viewport.height.as_f32() - h - pad).max(pad);
    point(
        px(position.x.as_f32().clamp(pad, max_x)),
        px(position.y.as_f32().clamp(pad, max_y)),
    )
}

/// One menu row: its label, the input a click sends, and its styling.
struct MenuItem {
    selector: &'static str,
    label: &'static str,
    open: ShellInput,
    danger: bool,
    chord: Option<String>,
}

impl MenuItem {
    fn plain(selector: &'static str, label: &'static str, open: ShellInput) -> Self {
        Self {
            selector,
            label,
            open,
            danger: false,
            chord: None,
        }
    }
}

fn menu_item(item: MenuItem, ui: &mut Ui) -> Stateful<Div> {
    let MenuItem {
        selector,
        label,
        open,
        danger,
        chord,
    } = item;
    let aria = match &chord {
        Some(chord) => format!("{label} {chord}"),
        None => label.to_owned(),
    };
    hrow(space::SP_2)
        .id(element_id(selector))
        .debug_selector(|| selector.to_string())
        .role(Role::MenuItem)
        .aria_label(aria)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .when(danger, |row| {
            row.bg(tint::DANGER_BG)
                .border(px(layout::HAIRLINE))
                .border_color(tint::DANGER_BORDER)
                .child(glyph(failed_glyph()))
        })
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            view.close_context_menu(cx);
            let _delivery = view.emit(open.clone(), cx);
        }))
        .child(body(label, if danger { state::ERROR } else { color::FG }))
        .when_some(chord, |row, chord| {
            row.child(div().flex_1()).child(meta(chord))
        })
}
