//! Renders described vocabulary-v0 nodes and wires their input events.

use gpui::{
    AnyElement, ClickEvent, Div, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{ShellInput, ShellSurface, ViewerInput};
use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use crate::describe::tree::{Axis, NodeDesc, NodeKind};
use crate::render::Ui;
use crate::render::style::{HAIRLINE, body, element_id, typed};
use crate::tokens::{color, opacity, radius, row, space, typo};
use crate::view::InputTarget;

/// Viewer that owns a rendered surface.
#[derive(Clone, Debug)]
pub(crate) struct SurfaceTarget {
    /// Target instance.
    pub(crate) instance: InstanceId,
    /// Surface of the nodes.
    pub(crate) surface: ShellSurface,
}

impl SurfaceTarget {
    fn scope(&self, desc: &NodeDesc) -> String {
        format!(
            "{}/{}{}",
            surface_name(self.surface),
            self.instance.as_str(),
            desc.lineage
        )
    }

    fn input(&self, key: &str, event: InputEvent) -> ShellInput {
        ShellInput::Viewer(ViewerInput::new(
            self.instance.clone(),
            self.surface,
            key,
            event,
        ))
    }
}

/// Stable surface name used in scopes and test selectors.
pub(crate) fn surface_name(surface: ShellSurface) -> &'static str {
    match surface {
        ShellSurface::Main => "main",
        ShellSurface::Tools => "tools",
        ShellSurface::WorkerPanel => "workerpanel",
        ShellSurface::StatusBar => "statusbar",
        ShellSurface::Tray => "tray",
    }
}

/// Renders one surface's root nodes.
pub(crate) fn surface(nodes: &[NodeDesc], target: &SurfaceTarget, ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .children(nodes.iter().map(|desc| node(desc, target, ui)))
}

fn node(desc: &NodeDesc, target: &SurfaceTarget, ui: &mut Ui) -> AnyElement {
    match &desc.kind {
        NodeKind::Stack {
            axis,
            gap,
            grow,
            children,
        } => div()
            .flex()
            .when(*axis == Axis::Horizontal, |stack| {
                stack.flex_row().items_center()
            })
            .when(*axis == Axis::Vertical, |stack| stack.flex_col())
            .gap(px(*gap))
            .when(*grow, |stack| stack.flex_grow(1.0).flex_shrink(1.0))
            .min_w(px(0.0))
            .min_h(px(0.0))
            .children(children.iter().map(|child| node(child, target, ui)))
            .into_any_element(),
        NodeKind::Text { text, hue } => typed(text.clone(), typo::BODY, *hue).into_any_element(),
        NodeKind::Button { label, enabled } => {
            button(desc, label, *enabled, target, ui).into_any_element()
        }
        NodeKind::Input {
            placeholder,
            enabled,
        } => input(desc, placeholder, *enabled, target, ui).into_any_element(),
    }
}

fn button(
    desc: &NodeDesc,
    label: &str,
    enabled: bool,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> impl IntoElement {
    let selector = format!("{}:{}", surface_name(target.surface), desc.key);
    let press = target.input(&desc.key, InputEvent::Press);
    div()
        .id(element_id(target.scope(desc)))
        .debug_selector(|| selector)
        .flex()
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_2)
        // TBD: patterns.md requires an inline disabled reason beside every
        // disabled control, but vocabulary v0 has no reason field. No text is
        // invented here.
        .when(!enabled, |button| button.opacity(opacity::DISABLED_OPACITY))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(color::BG_3))
                .active(|style| style.bg(color::BG_4))
                .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
                    // A refused press has no draft to keep; the model's notice carries it.
                    let _delivery = view.emit(press.clone(), cx);
                }))
        })
        .child(body(label.to_owned(), color::FG))
}

fn input(
    desc: &NodeDesc,
    placeholder: &str,
    enabled: bool,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> impl IntoElement {
    let scope = target.scope(desc);
    let selector = format!("{}:{}", surface_name(target.surface), desc.key);
    let field = div()
        .id(element_id(scope.clone()))
        .debug_selector(|| selector)
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w(px(0.0))
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_0);
    // VT-8: marking the field rendered keeps its draft and focus handle while
    // it is disabled, so toggling `enabled` is an in-place update (VE-24).
    let (handle, draft) = ui.inputs.field(&scope, ui.cx);
    let text = if draft.is_empty() {
        body(placeholder.to_owned(), color::FG_DIM)
    } else {
        body(draft, color::FG)
    };
    if !enabled {
        // TBD: inline disabled reason, same open question as the button.
        return field.opacity(opacity::DISABLED_OPACITY).child(text);
    }
    let focused = handle.is_focused(ui.window);
    let target = InputTarget {
        scope,
        instance: target.instance.clone(),
        surface: target.surface,
        key: desc.key.clone(),
    };
    field
        .track_focus(&handle)
        .cursor_text()
        .on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
            view.key_down(&target, event, cx);
        }))
        .child(text)
        .when(focused, |field| field.child(caret()))
}

/// Text cursor in `accent`, drawn after the draft text.
fn caret() -> Div {
    div()
        .flex_none()
        .w(px(HAIRLINE))
        .h(px(typo::BODY.line))
        .bg(color::ACCENT)
}
