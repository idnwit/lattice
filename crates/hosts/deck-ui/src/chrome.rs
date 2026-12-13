//! Minimal desktop chrome primitives for the R4 shell frame.

use std::rc::Rc;

use lattice_deck_model::{LinkMark, LinkState, ShellInput, WorkerRailEntry};
use nsh_core::prelude::*;

use crate::style::{FOCUS_BAR, HAIRLINE, body, hrow, label, meta, spacer};
use crate::tokens::{color, opacity, radius, row, space, state, typo};
use crate::tree::Delivery;

/// A state glyph: shape and hue together, never hue alone.
pub(crate) fn state_glyph(link: &LinkState) -> Text {
    mark_glyph(link.mark())
}

fn mark_glyph(mark: LinkMark) -> Text {
    let (glyph, tint) = match mark {
        LinkMark::FilledDot => ("●", color::STATUS_LIVE),
        LinkMark::HollowRing => ("○", color::STATUS_LIVE),
        LinkMark::Bar => ("▮", color::STATUS_WAIT),
        LinkMark::ErrorSquare => ("■", color::STATUS_ALERT),
        // tokens.json names the offline shape `ring-dim`: a dotted ring keeps
        // it shape-distinct from the solid relay ring while using only the
        // existing offline hue token.
        LinkMark::DimRing => ("◌", state::OFFLINE),
    };
    meta(glyph).text_color(tint)
}

/// Alert glyph of not-delivered notices: the error square in the alert hue.
pub(crate) fn alert_glyph() -> Text {
    mark_glyph(LinkMark::ErrorSquare)
}

/// Title bar with global identity and active-worker link context.
pub(crate) fn title_bar(worker: String, link: Option<LinkState>) -> View {
    hrow(space::SP_3)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .bg(color::BG_1)
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(
            hrow(space::SP_2)
                .child(
                    view()
                        .w(px(space::SP_2))
                        .h(px(space::SP_4))
                        .bg(color::ACCENT),
                )
                .child(
                    body("lattice", color::FG)
                        .font_family(typo::MONO_UI.family)
                        .font_weight(FontWeight(typo::HEADING.weight)),
                ),
        )
        .child(meta(format!("/ {worker}")))
        .child(spacer())
        .child(match link {
            Some(link) => hrow(space::SP_2)
                .child(state_glyph(&link))
                .child(meta(link.label()).text_color(color::FG_MUTED)),
            None => view(),
        })
}

pub(crate) fn worker_row(
    entry: WorkerRailEntry,
    on_input: Rc<dyn Fn(ShellInput) -> Delivery>,
) -> View {
    let id = entry.id().clone();
    let selected = entry.active();
    let monogram = entry
        .title()
        .chars()
        .next()
        .map(|char| char.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_owned());
    view()
        .flex_none()
        .size(px(row::ROW_KEY))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .bg(if selected { color::BG_2 } else { color::BG_1 })
        .border(px(HAIRLINE))
        .border_color(if selected {
            color::LINE_STRONG
        } else {
            color::LINE
        })
        .when(selected, |button| {
            button
                .border_l(px(FOCUS_BAR))
                .border_l_color(color::FG_MUTED)
        })
        .hover(|style| style.bg(color::BG_2))
        .active(|style| style.bg(color::BG_4))
        .role(AccessibilityRole::Button)
        .label(entry.title().to_owned())
        .accessibility_state(AccessibilityState {
            selected,
            ..AccessibilityState::default()
        })
        .on_press(move |_: &PressEvent| {
            // Worker selection is device-local chrome; no delivery to surface.
            let _delivery = on_input(ShellInput::Chrome(
                lattice_deck_model::ChromeInput::SelectWorker(id.clone()),
            ));
        })
        .child(
            view()
                .items_center()
                .gap(px(space::SP_1))
                .child(body(monogram, color::FG))
                .child(state_glyph(entry.link())),
        )
}

/// Compact panel column.
pub(crate) fn panel(name: &'static str, width: f32, edge: PanelEdge) -> View {
    let panel = view()
        .flex_none()
        .w(px(width))
        .min_h(px(0.0))
        .bg(color::BG_1)
        .border_color(color::LINE)
        .label(name);
    match edge {
        PanelEdge::Left => panel.border_r(px(HAIRLINE)),
        PanelEdge::Right => panel.border_l(px(HAIRLINE)),
    }
}

/// Panel edge used for its divider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelEdge {
    /// Divider on the right.
    Left,
    /// Divider on the left.
    Right,
}

/// Empty region copy with a next-action hint.
pub(crate) fn empty_state(title: &'static str, detail: &'static str) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(space::SP_2))
        .p(px(space::SP_6))
        .child(body(title, color::FG_MUTED))
        .child(meta(detail))
}

/// Status bar shell. It is always visible; the link glyph and FB status-bar
/// copy follow the reactive link state.
pub(crate) fn status_bar(link: impl IntoReactive<Option<(LinkState, String)>>) -> View {
    let link = link.into_reactive();
    let glyph_link = link.clone();
    hrow(space::SP_3)
        .flex_none()
        .h(px(row::ROW_XS))
        .px(px(space::SP_3))
        .bg(color::BG_1)
        .border_t(px(HAIRLINE))
        .border_color(color::LINE)
        .child(dynamic(move || match glyph_link.get() {
            Some((link, _)) => state_glyph(&link).into_element(),
            None => view().into_element(),
        }))
        .child(dynamic(move || {
            meta(link.get().map(|(_, copy)| copy).unwrap_or_default()).into_element()
        }))
}

/// Section label used inside extension panels.
pub(crate) fn section_label(text: &'static str) -> Text {
    label(text)
}

/// Disabled opacity from the token.
pub(crate) fn disabled_opacity(enabled: bool) -> f32 {
    if enabled {
        1.0
    } else {
        opacity::DISABLED_OPACITY
    }
}
