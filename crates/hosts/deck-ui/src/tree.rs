//! Generic vocabulary-v0 view-tree interpreter.
//!
//! Rows are keyed by a length-encoded lineage of node keys and widget variants.
//! Property-only updates therefore update in place, sibling order changes reuse
//! rows, and a parent or variant change recreates the whole descendant lineage.

use std::rc::Rc;

use lattice_input_events::InputEvent;
use lattice_view_tree::{Tone, ViewNode, Widget};
use nsh_core::prelude::*;

use crate::chrome::disabled_opacity;
use crate::style::{HAIRLINE, body, typed};
use crate::tokens::{SPACE_SCALE, color, radius, row, space, typo};

/// One event emitted by a rendered view-tree node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewerEvent {
    /// View-node key.
    pub key: String,
    /// Input event payload.
    pub event: InputEvent,
}

/// Host verdict on one emitted event.
///
/// A submitted draft is cleared only after `Accepted`; a `Refused` event keeps
/// the typed text so nothing the user wrote is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The event was routed to its viewer.
    Accepted,
    /// The event was refused and not delivered.
    Refused,
}

/// Host callback receiving view-tree events.
pub type EventSink = Rc<dyn Fn(ViewerEvent) -> Delivery>;

#[derive(Clone, Debug, PartialEq)]
struct NodeItem {
    node: ViewNode,
    lineage: String,
}

/// Interprets one projected vocabulary-v0 surface.
///
/// The input vector must already be structural-surface-projected. A node whose
/// parent is absent from the projection is treated as a local surface root.
pub fn view_tree(nodes: impl IntoReactive<Vec<ViewNode>>, on_event: EventSink) -> View {
    let nodes = nodes.into_reactive();
    let roots = nodes.clone();
    view().flex_1().min_w(px(0.0)).min_h(px(0.0)).child(each(
        move || items_for_parent(&roots.get(), None),
        |item| item.lineage.clone(),
        move |item, _| render_node(item, nodes.clone(), on_event.clone()),
    ))
}

fn render_node(
    item: ReadSignal<NodeItem>,
    nodes: Reactive<Vec<ViewNode>>,
    on_event: EventSink,
) -> AnyElement {
    let initial = item.get_untracked();
    let key = initial.node.key.clone();
    match initial.node.widget {
        Widget::Column { .. } | Widget::Row { .. } => container(
            item,
            nodes,
            on_event,
            key,
            matches!(initial.node.widget, Widget::Row { .. }),
        )
        .into_element(),
        Widget::Text { .. } => text_node(item, key).into_element(),
        Widget::Button { .. } => button_node(item, key, on_event).into_element(),
        Widget::Input { .. } => input_node(item, key, on_event).into_element(),
    }
}

fn container(
    item: ReadSignal<NodeItem>,
    nodes: Reactive<Vec<ViewNode>>,
    on_event: EventSink,
    key: String,
    row_direction: bool,
) -> View {
    let parent = key.clone();
    let child_nodes = nodes.clone();
    let gap_item = item;
    let container = view()
        .when(row_direction, |container| {
            container.flex_row().items_center()
        })
        .gap(move || px(gap_points(container_props(&gap_item.get().node.widget).0)))
        .flex_grow(move || {
            if container_props(&gap_item.get().node.widget).1 {
                1.0_f32
            } else {
                0.0_f32
            }
        })
        .flex_shrink(move || {
            if container_props(&gap_item.get().node.widget).1 {
                1.0_f32
            } else {
                0.0_f32
            }
        })
        .min_w(px(0.0))
        .min_h(px(0.0))
        .test_id(&format!("view:{key}"));
    container.child(each(
        move || items_for_parent(&child_nodes.get(), Some(&parent)),
        |child| child.lineage.clone(),
        move |child, _| render_node(child, nodes.clone(), on_event.clone()),
    ))
}

fn text_node(item: ReadSignal<NodeItem>, key: String) -> Text {
    let text_item = item;
    typed(
        text(move || match &text_item.get().node.widget {
            Widget::Text { text, .. } => text.clone(),
            _ => String::new(),
        }),
        typo::BODY,
    )
    .text_color(move || match &text_item.get().node.widget {
        Widget::Text {
            tone: Tone::Muted, ..
        } => color::FG_MUTED,
        _ => color::FG,
    })
    .test_id(&format!("view:{key}"))
}

fn button_node(item: ReadSignal<NodeItem>, key: String, on_event: EventSink) -> View {
    let press_item = item;
    let press_key = key.clone();
    view()
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_2)
        .hover(|style| style.bg(color::BG_3))
        .active(|style| style.bg(color::BG_4))
        // TBD: patterns.md requires an inline disabled reason beside every
        // disabled control, but neither vocabulary v0 nor docs/specs/ui defines
        // reason copy or a reason field for generic nodes. No text is invented
        // here; add it once the spec owns the strings.
        .opacity(move || disabled_opacity(button_enabled(&press_item.get().node.widget)))
        .disabled(move || !button_enabled(&press_item.get().node.widget))
        .role(AccessibilityRole::Button)
        .test_id(&format!("view:{key}"))
        .on_press(move |_: &PressEvent| {
            if button_enabled(&press_item.get().node.widget) {
                // A refused press has no draft to keep; the notice carries it.
                let _delivery = on_event(ViewerEvent {
                    key: press_key.clone(),
                    event: InputEvent::Press,
                });
            }
        })
        .child(dynamic(move || match &item.get().node.widget {
            Widget::Button { label, .. } => body(label.clone(), color::FG).into_element(),
            _ => view().into_element(),
        }))
}

fn input_node(item: ReadSignal<NodeItem>, key: String, on_event: EventSink) -> View {
    let draft = signal(String::new());
    let change_draft = draft;
    let submit_draft = draft;
    let enabled_item = item;
    let submit_key = key.clone();
    let field = typed(nsh_core::element::input(), typo::BODY)
        .flex_1()
        .value(move || draft.get())
        .placeholder(move || match &enabled_item.get().node.widget {
            Widget::Input { placeholder, .. } => placeholder.clone(),
            _ => String::new(),
        })
        .placeholder_color(color::FG_DIM)
        .text_color(color::FG)
        .submit_behavior(SubmitBehavior::Submit)
        .disabled(move || !input_enabled(&enabled_item.get().node.widget))
        .on_change(move |value: &str| change_draft.set(value.to_owned()))
        .on_submit(move |text: &str| {
            if input_enabled(&enabled_item.get().node.widget) {
                let delivery = on_event(ViewerEvent {
                    key: submit_key.clone(),
                    event: InputEvent::Submit {
                        text: text.to_owned(),
                    },
                });
                if delivery == Delivery::Accepted {
                    submit_draft.set(String::new());
                }
            }
        });
    view()
        .flex_none()
        .w_full()
        .flex_row()
        .items_center()
        .min_w(px(0.0))
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .justify_center()
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_0)
        // TBD: inline disabled reason, same open question as the button above.
        .opacity(move || disabled_opacity(input_enabled(&item.get().node.widget)))
        .test_id(&format!("view:{key}"))
        .child(field)
}

fn container_props(widget: &Widget) -> (u32, bool) {
    match widget {
        Widget::Column { gap, grow } | Widget::Row { gap, grow } => (*gap, *grow),
        _ => (0, false),
    }
}

fn button_enabled(widget: &Widget) -> bool {
    matches!(widget, Widget::Button { enabled: true, .. })
}

fn input_enabled(widget: &Widget) -> bool {
    matches!(widget, Widget::Input { enabled: true, .. })
}

fn gap_points(ordinal: u32) -> f32 {
    if ordinal == 0 {
        return 0.0;
    }
    let index = usize::try_from(ordinal.saturating_sub(1)).unwrap_or(usize::MAX);
    SPACE_SCALE
        .get(index)
        .or_else(|| SPACE_SCALE.last())
        .copied()
        .unwrap_or(0.0)
}

fn items_for_parent(nodes: &[ViewNode], parent: Option<&str>) -> Vec<NodeItem> {
    nodes
        .iter()
        .filter(|node| in_parent(nodes, node, parent))
        .map(|node| NodeItem {
            node: node.clone(),
            lineage: lineage(nodes, node),
        })
        .collect()
}

fn in_parent(nodes: &[ViewNode], node: &ViewNode, parent: Option<&str>) -> bool {
    match parent {
        Some(parent) => node.parent.as_deref() == Some(parent),
        None => {
            node.parent.is_none()
                || node
                    .parent
                    .as_deref()
                    .is_some_and(|missing| !nodes.iter().any(|candidate| candidate.key == missing))
        }
    }
}

fn lineage(nodes: &[ViewNode], node: &ViewNode) -> String {
    let mut segments = Vec::new();
    let mut current = node;
    loop {
        segments.push(format!(
            "{}:{}:{}",
            variant(&current.widget),
            current.key.len(),
            current.key
        ));
        let Some(parent) = current.parent.as_deref() else {
            break;
        };
        let Some(next) = nodes.iter().find(|candidate| candidate.key == parent) else {
            break;
        };
        current = next;
    }
    segments.reverse();
    segments.join("/")
}

fn variant(widget: &Widget) -> u8 {
    match widget {
        Widget::Column { .. } => 0,
        Widget::Row { .. } => 1,
        Widget::Text { .. } => 2,
        Widget::Button { .. } => 3,
        Widget::Input { .. } => 4,
    }
}
