//! Renders described v0 view-tree nodes and wires their input events.

use gpui::{
    AnyElement, ClickEvent, Div, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Role, Stateful, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{ShellInput, ShellSurface, ViewerInput};
use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use crate::describe::add_worker::{paste_field_border, paste_field_hover_border};
use crate::describe::tree::{Axis, NodeDesc, NodeKind};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button_scoped};
use crate::render::ime;
use crate::render::style::{body, element_id, label, typed};
use crate::render::tree_row::{compact_refresh_button, panel_row_button, tree_row};
use crate::tokens::{color, layout::HAIRLINE, opacity, radius, row, space, typo};
use crate::view::InputTarget;

/// Viewer that owns a rendered surface.
#[derive(Clone, Debug)]
pub(crate) struct SurfaceTarget {
    /// Target instance.
    pub(crate) instance: InstanceId,
    /// Surface of the nodes.
    pub(crate) surface: ShellSurface,
    /// Placement showing a main surface; `None` for extension fragments.
    ///
    /// One instance may attach in several tabs (WSPC-35), so each placement
    /// keeps its own drafts and focus.
    pub(crate) placement: Option<String>,
    /// Whether the placement currently holds host focus (WS-27, WS-29).
    pub(crate) focused: bool,
}

impl SurfaceTarget {
    /// Device-local identity of one node: surface, instance, length-encoded
    /// placement id, and node lineage.
    pub(crate) fn scope(&self, desc: &NodeDesc) -> String {
        let placement = self.placement.as_deref().unwrap_or_default();
        format!(
            "{}/{}/{}:{placement}{}",
            surface_name(self.surface),
            self.instance.as_str(),
            placement.len(),
            desc.lineage
        )
    }

    pub(crate) fn input(&self, key: &str, event: InputEvent) -> ShellInput {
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
    surface_with(nodes, target, ui, false)
}

/// Renders a workspace pane surface, filling the pane content box.
pub(crate) fn pane_surface(nodes: &[NodeDesc], target: &SurfaceTarget, ui: &mut Ui) -> Div {
    surface_with(nodes, target, ui, true)
}

fn surface_with(nodes: &[NodeDesc], target: &SurfaceTarget, ui: &mut Ui, fill: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .when(fill, |surface| surface.flex_1())
        .children(nodes.iter().map(|desc| node(desc, target, ui, false)))
}

struct StackProps<'a> {
    axis: Axis,
    gap: f32,
    grow: bool,
    children: &'a [NodeDesc],
}

fn node(desc: &NodeDesc, target: &SurfaceTarget, ui: &mut Ui, in_row: bool) -> AnyElement {
    match &desc.kind {
        NodeKind::Stack {
            axis,
            gap,
            grow,
            children,
        } => stack_node(
            desc,
            StackProps {
                axis: *axis,
                gap: *gap,
                grow: *grow,
                children,
            },
            target,
            ui,
            in_row,
        ),
        NodeKind::Text { text, hue } => {
            if target.surface == ShellSurface::Tools && in_row && !text.is_empty() {
                label(text.clone()).into_any_element()
            } else {
                typed(text.clone(), typo::BODY, *hue).into_any_element()
            }
        }
        NodeKind::Button { label, enabled } => {
            button(desc, label, *enabled, target, ui, in_row).into_any_element()
        }
        NodeKind::Input {
            placeholder,
            enabled,
        } => input(desc, placeholder, *enabled, target, ui).into_any_element(),
        NodeKind::Lines(lines) => {
            crate::render::terminal::lines(desc, lines, target, ui).into_any_element()
        }
        NodeKind::Terminal(terminal) => {
            crate::render::terminal::terminal(desc, terminal, target, ui).into_any_element()
        }
        NodeKind::TreeRow(row_desc) => tree_row(desc, row_desc, target, ui).into_any_element(),
        NodeKind::Unsupported => div().flex_none().into_any_element(),
    }
}

fn has_growing_vertical_child(children: &[NodeDesc]) -> bool {
    children.iter().any(|child| {
        matches!(
            &child.kind,
            NodeKind::Stack {
                axis: Axis::Vertical,
                grow: true,
                ..
            }
        )
    })
}

fn stack_node(
    desc: &NodeDesc,
    props: StackProps<'_>,
    target: &SurfaceTarget,
    ui: &mut Ui,
    in_row: bool,
) -> AnyElement {
    let is_panel = matches!(
        target.surface,
        ShellSurface::Tools | ShellSurface::WorkerPanel
    );
    let full_row = is_panel && props.axis == Axis::Horizontal && !in_row;
    let tools_vertical = target.surface == ShellSurface::Tools && props.axis == Axis::Vertical;
    let scroll_tools = tools_vertical && props.grow && !has_growing_vertical_child(props.children);
    let child_in_row = props.axis == Axis::Horizontal;
    let stack = div()
        .flex()
        .when(props.axis == Axis::Horizontal, |stack| {
            stack.flex_row().items_center()
        })
        .when(props.axis == Axis::Vertical, |stack| stack.flex_col())
        .when(full_row || tools_vertical, |stack| stack.w_full())
        .when(full_row && target.surface == ShellSurface::Tools, |stack| {
            stack
                .h(px(row::ROW_MD))
                .px(px(space::SP_3))
                .border_b(px(HAIRLINE))
                .border_color(color::LINE)
        })
        .when(full_row && target.surface != ShellSurface::Tools, |stack| {
            stack
                .px(px(space::SP_2))
                .pb(px(space::SP_1))
                .border_b(px(HAIRLINE))
                .border_color(color::LINE)
        })
        .gap(px(props.gap))
        .when(props.grow, |stack| stack.flex_grow(1.0).flex_shrink(1.0))
        .min_w(px(0.0))
        .min_h(px(0.0))
        .when(tools_vertical && props.grow && !scroll_tools, |stack| {
            stack.overflow_hidden()
        })
        .children(
            props
                .children
                .iter()
                .map(|child| node(child, target, ui, child_in_row)),
        );
    if scroll_tools {
        stack
            .id(element_id(target.scope(desc)))
            .overflow_y_scroll()
            .into_any_element()
    } else {
        stack.into_any_element()
    }
}

fn button(
    desc: &NodeDesc,
    label: &str,
    enabled: bool,
    target: &SurfaceTarget,
    ui: &mut Ui,
    in_row: bool,
) -> Stateful<Div> {
    let selector = format!("{}:{}", surface_name(target.surface), desc.key);
    let press = target.input(&desc.key, InputEvent::Press);
    let scope = target.scope(desc);
    // TBD: patterns.md requires an inline disabled reason beside every
    // disabled control, but vocabulary v0 has no reason field. No text is
    // invented here.
    let styled = match target.surface {
        ShellSurface::Tools if in_row && label == "↻" => {
            compact_refresh_button(scope, selector, label.to_owned(), enabled, ui)
        }
        ShellSurface::Tools | ShellSurface::WorkerPanel if !in_row => {
            panel_row_button(scope, selector, label.to_owned(), enabled, ui)
        }
        ShellSurface::Tools | ShellSurface::WorkerPanel => styled_button_scoped(
            scope,
            selector,
            label.to_owned(),
            ButtonVariant::Ghost,
            if target.surface == ShellSurface::Tools {
                row::ROW_XS
            } else {
                row::ROW_SM
            },
            enabled,
            ui,
        )
        .px(px(space::SP_2)),
        _ => styled_button_scoped(
            scope,
            selector,
            label.to_owned(),
            ButtonVariant::Secondary,
            row::ROW_SM,
            enabled,
            ui,
        ),
    };
    attach_press_click(styled, enabled, press, ui)
}

pub(crate) fn attach_press_click(
    styled: Stateful<Div>,
    enabled: bool,
    press: ShellInput,
    ui: &mut Ui,
) -> Stateful<Div> {
    if enabled {
        styled.on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // A refused press has no draft to keep; the model's notice carries it.
            cx.stop_propagation();
            let _delivery = view.emit(press.clone(), cx);
        }))
    } else {
        styled.on_click(|_, _, cx| cx.stop_propagation())
    }
}

fn input(
    desc: &NodeDesc,
    placeholder: &str,
    enabled: bool,
    target: &SurfaceTarget,
    ui: &mut Ui,
) -> impl IntoElement {
    let scope = target.scope(desc);
    // VT-8: marking the field rendered keeps its draft and focus handle while
    // it is disabled, so toggling `enabled` is an in-place update (VE-24).
    let (handle, draft) = ui.inputs.field(&scope, ui.cx);
    let focused = enabled && handle.is_focused(ui.window);
    let field = input_shell(desc, placeholder, target.surface, &scope, focused);
    let is_empty = draft.is_empty() && ui.composing(&scope).is_none();
    let text = if is_empty {
        body(placeholder.to_owned(), color::FG_DIM)
    } else {
        body(draft, color::FG)
    };
    if !enabled {
        // TBD: inline disabled reason, same open question as the button.
        return field
            .opacity(opacity::DISABLED_OPACITY)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(text.min_w(px(0.0)).truncate());
    }
    let handle = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let target = InputTarget {
        scope,
        instance: target.instance.clone(),
        surface: target.surface,
        key: desc.key.clone(),
    };
    let (head, tail) = ime::caret_slots(
        is_empty,
        focused,
        &target.scope,
        &handle,
        typo::BODY,
        ui,
        caret,
    );
    field
        .track_focus(&handle)
        .cursor_text()
        .when(!focused, |field| {
            field.hover(|style| style.border_color(paste_field_hover_border()))
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
            view.key_down(&target, event, cx);
        }))
        .children(head)
        .child(text.min_w(px(0.0)).truncate())
        .children(tail)
}

fn input_shell(
    desc: &NodeDesc,
    placeholder: &str,
    surface: ShellSurface,
    scope: &str,
    focused: bool,
) -> Stateful<Div> {
    let selector = format!("{}:{}", surface_name(surface), desc.key);
    let label = if placeholder.is_empty() {
        desc.key.clone()
    } else {
        placeholder.to_owned()
    };
    div()
        .id(element_id(scope.to_owned()))
        .debug_selector(|| selector)
        .role(Role::TextInput)
        .aria_label(label)
        .aria_placeholder(placeholder.to_owned())
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w(px(0.0))
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(paste_field_border(false, focused))
        .bg(color::BG_1)
}

/// Text cursor in `accent`, drawn after the draft text.
fn caret() -> Div {
    div()
        .flex_none()
        .w(px(HAIRLINE))
        .h(px(typo::BODY.line))
        .bg(color::ACCENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::describe::tree::describe_tree;
    use crate::fixtures::{demo_nodes, iid};

    #[test]
    fn placements_of_one_instance_keep_separate_scopes() {
        let nodes = describe_tree(&demo_nodes());
        let target = |placement: Option<&str>| SurfaceTarget {
            instance: iid(0),
            surface: ShellSurface::Main,
            placement: placement.map(str::to_owned),
            focused: false,
        };
        let scopes: Vec<_> = [Some("tab-1.a"), Some("tab-2.a"), None]
            .into_iter()
            .map(|placement| target(placement).scope(&nodes[0]))
            .collect();
        assert_ne!(scopes[0], scopes[1]);
        assert_ne!(scopes[0], scopes[2]);
    }
}
