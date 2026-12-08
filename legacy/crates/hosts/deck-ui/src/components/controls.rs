//! Controls (components.md): button, toggle, segmented control, port chip,
//! progress meter, icon button.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::interact::{Focus, dim, focusable, interactive, interactive_with};
use crate::style::{HAIRLINE, badge, body, hrow, selected_state};
use crate::tokens::{color, radius, row, space, state, tint, typo};

/// Meter track height (components.md: 3px).
const METER: f32 = 3.0;
/// Load at which a meter turns `waiting` (components.md: ≥ 85%).
const METER_HOT: u8 = 85;
/// Toggle track size (components.md: 30×16).
const TOGGLE: (f32, f32) = (30.0, 16.0);
/// Gap between track and knob.
const TOGGLE_PAD: f32 = 2.0;

/// Button variants (components.md › Button).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Accent fill. One per surface.
    Primary,
    /// `bg/2` fill, `line/strong` border.
    Secondary,
    /// Transparent, no border.
    Ghost,
    /// `danger/bg` fill, `danger/border` border, `error` text: destructive verbs.
    Danger,
}

/// A button with a verb label and an optional chord hint, `height` tall.
///
/// Add `.on_press(..)` for its action.
pub fn button(kind: ButtonKind, text: &str, chord: Option<&str>, height: f32) -> View {
    let (fg, weight) = match kind {
        ButtonKind::Primary => (color::ACCENT_INK, 600),
        ButtonKind::Secondary | ButtonKind::Ghost => (color::FG, 500),
        ButtonKind::Danger => (state::ERROR, 500),
    };
    let border = match kind {
        ButtonKind::Secondary => Some(color::LINE_STRONG),
        ButtonKind::Danger => Some(tint::DANGER_BORDER),
        ButtonKind::Primary | ButtonKind::Ghost => None,
    };
    let chord_fg = if kind == ButtonKind::Primary {
        fg
    } else {
        color::FG_DIM
    };
    let row = hrow(space::SP_2)
        .justify_center()
        .h(px(height))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .bg(rest_fill(kind))
        .when_some(border, |b, c| b.border(px(HAIRLINE)).border_color(c))
        .role(AccessibilityRole::Button)
        .label(text.to_owned())
        .child(body(text.to_owned(), fg).font_weight(FontWeight(weight)))
        .when_some(chord, |b, c| b.child(badge(c.to_owned(), chord_fg)));
    // A colored fill keeps its colour under hover and press: only focus shows.
    match hover_fill(kind) {
        None => focusable(row, Focus::Ring),
        Some(hover) => interactive_with(row, false, Focus::Ring, Some(hover)),
    }
}

/// Fill at rest (components.md › Button). Ghost is transparent.
pub(crate) fn rest_fill(kind: ButtonKind) -> Rgba {
    match kind {
        ButtonKind::Primary => color::ACCENT,
        ButtonKind::Secondary => color::BG_2,
        ButtonKind::Ghost => transparent_black().into(),
        ButtonKind::Danger => tint::DANGER_BG,
    }
}

/// Fill on hover. `None` for a colored fill (Primary, Danger): they keep it and show focus.
/// Secondary rests on `bg/2`, so its hover is `bg/3`; Ghost hovers on `bg/2`.
pub(crate) fn hover_fill(kind: ButtonKind) -> Option<Rgba> {
    match kind {
        ButtonKind::Primary | ButtonKind::Danger => None,
        ButtonKind::Secondary => Some(color::BG_3),
        ButtonKind::Ghost => Some(color::BG_2),
    }
}

/// A square tap target with a glyph, `row/touch` (44) on a side.
pub(crate) fn icon_button(glyph: &str, name: &str) -> View {
    let tap = view()
        .flex_none()
        .size(px(row::ROW_TOUCH))
        .items_center()
        .justify_center()
        .rounded(px(radius::R_6))
        .role(AccessibilityRole::Button)
        .label(name.to_owned())
        .child(body(glyph.to_owned(), color::FG).text_size(px(typo::TITLE.size)));
    interactive(tap, false, Focus::Ring)
}

/// Port chip: `⇄ n` in accent, thin accent border.
pub(crate) fn port_chip(count: u32) -> View {
    view()
        .px(px(space::SP_1))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::ACCENT_BORDER)
        .child(badge(format!("⇄ {count}"), color::ACCENT))
}

/// Segmented control (TTY / Visual). `selected` holds the chosen index; a press on a
/// segment writes its index there. Each segment shows hover, pressed and focus.
pub(crate) fn segmented(
    items: &[&str],
    selected: impl IntoReactive<usize>,
    on_select: impl Fn(usize) + 'static,
) -> View {
    let items: Vec<String> = items.iter().map(|s| (*s).to_owned()).collect();
    let selected = selected.into_reactive();
    let on_select: Rc<dyn Fn(usize)> = Rc::new(on_select);
    hrow(HAIRLINE)
        .p(px(HAIRLINE))
        .border(px(HAIRLINE))
        .border_color(color::LINE)
        .rounded(px(radius::R_3))
        .child(dynamic(move || {
            let picked = selected.get();
            items
                .iter()
                .enumerate()
                .map(|(i, item)| segment(item, i, i == picked, Rc::clone(&on_select)))
                .collect::<Vec<_>>()
        }))
}

fn segment(item: &str, index: usize, on: bool, on_select: Rc<dyn Fn(usize)>) -> View {
    let seg = view()
        .px(px(space::SP_1))
        .rounded(px(radius::R_3))
        .role(AccessibilityRole::Button)
        .label(item.to_owned())
        .accessibility_state(selected_state(on))
        .child(badge(
            item.to_owned(),
            if on { color::FG } else { color::FG_MUTED },
        ));
    interactive(seg, on, Focus::Ring).on_press(move |_: &PressEvent| on_select(index))
}

/// Progress meter: caption over a 3px bar. At 85% and above it turns `waiting`.
pub(crate) fn meter(caption: &str, pct: u8) -> View {
    let fill = if pct >= METER_HOT {
        state::WAITING
    } else {
        color::FG_MUTED
    };
    view()
        .flex_1()
        .gap(px(space::SP_1))
        .child(badge(caption.to_owned(), color::FG_MUTED))
        .child(
            view()
                .h(px(METER))
                .bg(color::LINE)
                .child(view().h_full().w(relative(f32::from(pct) / 100.0)).bg(fill)),
        )
}

/// Switch: 30×16 track, 12px knob. On: accent track, knob right.
///
/// `name` names the target (role `switch`). A disabled switch is dimmed.
pub(crate) fn toggle(on: bool, enabled: bool, name: String) -> View {
    let track = if on {
        color::ACCENT
    } else {
        color::LINE_STRONG
    };
    let switch = view()
        .flex_none()
        .flex_row()
        .w(px(TOGGLE.0))
        .h(px(TOGGLE.1))
        .p(px(TOGGLE_PAD))
        .rounded_full()
        .bg(track)
        .when(on, |t| t.justify_end())
        .opacity(dim(!enabled))
        .role(AccessibilityRole::Switch)
        .label(name)
        .accessibility_state(crate::style::selected_state(on))
        .child(
            view()
                .size(px(TOGGLE.1 - 2.0 * TOGGLE_PAD))
                .rounded_full()
                .bg(color::FG),
        );
    // Hover: border `line/strong` to `fg/dim` (components.md › Interaction states).
    let hover = switch.hover(|s| s.border(px(HAIRLINE)).border_color(color::FG_DIM));
    focusable(hover, Focus::Ring)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_rests_on_bg2_and_hovers_on_bg3() {
        assert_eq!(rest_fill(ButtonKind::Secondary), color::BG_2);
        assert_eq!(hover_fill(ButtonKind::Secondary), Some(color::BG_3));
    }

    #[test]
    fn ghost_hovers_on_bg2() {
        assert_eq!(hover_fill(ButtonKind::Ghost), Some(color::BG_2));
    }

    #[test]
    fn primary_and_danger_keep_their_fill_on_hover() {
        assert_eq!(hover_fill(ButtonKind::Primary), None);
        assert_eq!(hover_fill(ButtonKind::Danger), None);
    }
}
