//! Worker rail: one entry per worker, `+` for Add worker, the Settings gear at the bottom
//! (components.md › Worker rail; specs/features/settings.md, rule 18).

use std::rc::Rc;

use nsh_core::prelude::*;

use super::glyph::{Status, state_glyph};
use super::interact::{Focus, interactive};
use crate::style::{FOCUS_BAR, HAIRLINE, MONO_BADGE, badge, body, selected_state, typed};
use crate::tokens::{color, radius, row, space, state, typo};

/// Rail width (canvas: 52).
pub(crate) const RAIL_W: f32 = row::ROW_TOUCH + space::SP_2;
/// Rail badge size (canvas: 14).
const RAIL_BADGE: f32 = 14.0;

/// An entry in the worker rail.
#[derive(Debug, Clone, PartialEq)]
pub struct RailItem {
    /// Two-letter monogram, or `∗` for all workers.
    pub mono: String,
    /// Link state; `None` for the all-workers entry.
    pub status: Option<Status>,
    /// The entry is selected.
    pub selected: bool,
}

/// Worker rail: monograms with link glyphs, `+`, and the `⌘1–9` hint.
///
/// `waiting` shows the waiting badge on the selected and the all-workers entries.
/// `on_select` hears a press on an entry, with its index; `on_add` hears `+` (Add worker,
/// patterns.md).
pub fn worker_rail(
    items: &[RailItem],
    waiting: impl IntoReactive<bool>,
    on_select: impl Fn(usize) + 'static,
    on_add: impl Fn() + 'static,
) -> View {
    let waiting = waiting.into_reactive();
    let on_select = Rc::new(on_select);
    view()
        .flex_none()
        .w(px(RAIL_W))
        .items_center()
        .gap(px(space::SP_2))
        .py(px(space::SP_2))
        .bg(color::BG_0)
        .border_r(px(HAIRLINE))
        .border_color(color::LINE)
        .role(AccessibilityRole::Tablist)
        .children(items.iter().enumerate().map(|(i, item)| {
            let on_select = on_select.clone();
            rail_item(item, waiting.clone()).on_press(move |_: &PressEvent| on_select(i))
        }))
        .child(view().w(px(space::SP_6)).h(px(HAIRLINE)).bg(color::LINE))
        .child(
            rail_button(body("+", color::FG_MUTED))
                .border_dashed()
                .border_color(color::LINE_STRONG)
                .role(AccessibilityRole::Button)
                .label("Add worker")
                .on_press(move |_: &PressEvent| on_add()),
        )
        .child(view().flex_1())
        .child(badge("⌘1–9", color::FG_DIM))
}

/// The rail's Settings button (components.md › Worker rail; specs/features/settings.md, rule 18):
/// a 1px `line` divider `sp/6` wide, then the `gear` the size of a rail entry. Active (the
/// Settings tab shows): `bg/2`, `line/strong` border and a 2px `fg/muted` left bar, never
/// `accent`. Chain it after [`worker_rail`] to pin it to the rail bottom.
///
/// TBD: the `gear` icon (tokens.md › Icons) has no drawing in this crate yet; `⚙` stands in,
/// and the label names it.
pub fn rail_settings(active: bool, on_open: impl Fn() + 'static) -> View {
    let gear = rail_selected(
        rail_button(body("⚙", if active { color::FG } else { color::FG_MUTED })),
        active,
    )
    .role(AccessibilityRole::Button)
    .label("Settings")
    .accessibility_state(selected_state(active))
    .on_press(move |_: &PressEvent| on_open());
    view()
        .flex_none()
        .items_center()
        .gap(px(space::SP_2))
        .child(view().w(px(space::SP_6)).h(px(HAIRLINE)).bg(color::LINE))
        .child(gear)
}

/// A rail button's interaction states. Selected (components.md › Interaction states, Worker
/// rail entry): `bg/2`, 1px `line/strong` border and a 2px `fg/muted` left bar, never
/// `accent` (accent marks focus only). Otherwise `bg/1` and `line`.
fn rail_selected(button: View, selected: bool) -> View {
    let (bg, border) = if selected {
        (color::BG_2, color::LINE_STRONG)
    } else {
        (color::BG_1, color::LINE)
    };
    // Not `interactive`'s selected: that keeps `bg/3`, the rule of rows and tabs.
    interactive(button, false, Focus::Ring)
        .bg(bg)
        .border_color(border)
        .when(selected, |b| {
            b.border_l(px(FOCUS_BAR)).border_l_color(color::FG_MUTED)
        })
}

fn rail_button(content: Text) -> View {
    view()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .border(px(HAIRLINE))
        .child(content)
}

fn rail_item(item: &RailItem, waiting: Reactive<bool>) -> View {
    // The waiting agent runs on the picked worker; `∗` counts all workers.
    let has_waiter = item.selected || item.status.is_none();
    let fg = if item.status == Some(Status::Offline) {
        color::FG_DIM
    } else {
        color::FG
    };
    let mono = typed(text(item.mono.clone()), typo::MONO_UI)
        .font_weight(FontWeight(typo::HEADING.weight))
        .text_color(fg);
    rail_selected(rail_button(mono), item.selected)
        .relative()
        .role(AccessibilityRole::Tab)
        .label(item.mono.clone())
        .accessibility_state(selected_state(item.selected))
        .when_some(item.status, |b, s| {
            b.child(
                view()
                    .absolute()
                    .right(px(3.0))
                    .bottom(px(3.0))
                    .child(state_glyph(s)),
            )
        })
        .when(has_waiter, |b| {
            b.child(dynamic(move || waiting.get().then(|| wait_badge(1))))
        })
}

fn wait_badge(n: u32) -> View {
    view()
        .absolute()
        .top(px(-space::SP_1))
        .right(px(-space::SP_1))
        .min_w(px(RAIL_BADGE))
        .h(px(RAIL_BADGE))
        .px(px(3.0))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(state::WAITING)
        .child(
            badge(n.to_string(), color::BG_0)
                .text_size(px(MONO_BADGE - 1.0))
                .font_weight(FontWeight(700)),
        )
}
