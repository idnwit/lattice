//! Interaction states (components.md › Interaction states): the one place that
//! styles hover, focus, pressed and disabled for every clickable control.

use nsh_core::prelude::*;

use crate::style::{FOCUS_BAR, HAIRLINE};
use crate::tokens::{color, opacity};

/// Where the pointer is on a control. Focus is a separate ring, see [`interactive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Nothing happens to it.
    Rest,
    /// A pointer rests on it (`bg/2`).
    Hover,
    /// A press is held on it (`bg/4`).
    Pressed,
}

/// Fill a control takes from its phase, or `None` for no change.
///
/// Selected stays `bg/3` in every phase. Pressed is never `accent`.
pub(crate) fn fill(selected: bool, phase: Phase) -> Option<Rgba> {
    if selected {
        return Some(color::BG_3);
    }
    match phase {
        Phase::Rest => None,
        Phase::Hover => Some(color::BG_2),
        Phase::Pressed => Some(color::BG_4),
    }
}

/// Opacity of a control: [`opacity::DISABLED_OPACITY`] when it cannot act now.
pub(crate) fn dim(disabled: bool) -> f32 {
    if disabled {
        opacity::DISABLED_OPACITY
    } else {
        1.0
    }
}

/// How a focused control shows focus (components.md › Interaction states).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    /// 1px inset `accent` ring on every side (`focus.pane`).
    Ring,
    /// 2px `accent` bar on the top edge (`focus.tab`).
    Top,
    /// 2px `accent` bar on the bottom edge (`focus.toolTab`).
    Bottom,
    /// 2px `accent` bar on the left edge (`focus.row`).
    Left,
}

/// Makes a view focusable and shows `shape` only for keyboard focus.
pub(crate) fn focusable(v: View, shape: Focus) -> View {
    v.focusable(true).focus_visible(move |s| match shape {
        Focus::Ring => s.border(px(HAIRLINE)).border_color(color::ACCENT),
        Focus::Top => s.border_t(px(FOCUS_BAR)).border_t_color(color::ACCENT),
        Focus::Bottom => s.border_b(px(FOCUS_BAR)).border_b_color(color::ACCENT),
        Focus::Left => s.border_l(px(FOCUS_BAR)).border_l_color(color::ACCENT),
    })
}

/// Makes a clickable view show hover, pressed and focus. `selected` keeps `bg/3` under
/// every phase.
pub(crate) fn interactive(v: View, selected: bool, shape: Focus) -> View {
    interactive_with(v, selected, shape, fill(selected, Phase::Hover))
}

/// [`interactive`] with its own hover fill, for a variant that differs (a Secondary button).
pub(crate) fn interactive_with(v: View, selected: bool, shape: Focus, hover: Option<Rgba>) -> View {
    let rest = fill(selected, Phase::Rest);
    let pressed = fill(selected, Phase::Pressed);
    focusable(v, shape)
        .when_some(rest, |v, c| v.bg(c))
        .when_some(hover, |v, c| v.hover(move |s| s.bg(c)))
        .when_some(pressed, |v, c| v.active(move |s| s.bg(c)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::color;

    #[test]
    fn rest_has_no_interaction_fill() {
        assert_eq!(fill(false, Phase::Rest), None);
    }

    #[test]
    fn hover_is_bg2_never_bg3() {
        assert_eq!(fill(false, Phase::Hover), Some(color::BG_2));
    }

    #[test]
    fn pressed_is_bg4_and_never_accent() {
        let pressed = fill(false, Phase::Pressed).expect("pressed has a fill");
        assert!(pressed == color::BG_4);
        assert!(pressed != color::ACCENT);
    }

    #[test]
    fn selected_keeps_bg3_under_hover_and_press() {
        assert_eq!(fill(true, Phase::Rest), Some(color::BG_3));
        assert_eq!(fill(true, Phase::Hover), Some(color::BG_3));
        assert_eq!(fill(true, Phase::Pressed), Some(color::BG_3));
    }

    #[test]
    fn disabled_dims_by_the_token_and_enabled_is_opaque() {
        assert_eq!(dim(true), crate::tokens::opacity::DISABLED_OPACITY);
        assert_eq!(dim(false), 1.0);
    }
}
