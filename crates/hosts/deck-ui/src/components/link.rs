//! Link chip and Link notice (components.md › Link chip, Link notice;
//! specs/core/01-connectivity.md › Link states, Input notice).

use nsh_core::prelude::*;

use super::controls::{ButtonKind, button};
use super::glyph::{Status, state_glyph};
use crate::style::{HAIRLINE, body, hrow, meta};
use crate::tokens::{color, radius, row, space, typo};

/// Link notice text size on desktop (components.md › Link notice: 12px). Not a token.
const NOTICE_TEXT: f32 = 12.0;

/// Link chip: link glyph + `direct · 18ms`, `relay · 64ms`, or `stalled · relay` (the
/// `waiting` bar, no RTT) on a `row/xs` chip.
pub fn link_chip(status: Status, text: &str) -> View {
    hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_XS))
        .px(px(space::SP_2))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE)
        .bg(color::BG_1)
        .label(text.to_owned())
        .child(state_glyph(status))
        .child(meta(text.to_owned()).text_color(color::FG_MUTED))
}

/// What a Link notice shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkNotice {
    /// `Waiting` while inputs are in flight; `Error` once they were not delivered.
    pub status: Status,
    /// The line (`stalled · 2 inputs in flight · arrives in order when the link recovers`).
    pub text: String,
    /// The last inputs (`git status · cargo build`).
    pub inputs: String,
    /// Offers `Dismiss` (the not-delivered variants).
    pub dismiss: bool,
}

/// Link notice: one line in a pane, above its input. `mobile` takes the touch sizes:
/// `r/12`, 13px text, a 44px `Dismiss`.
pub fn link_notice(notice: &LinkNotice, mobile: bool, on_dismiss: impl Fn() + 'static) -> View {
    let (corner, size, tap) = if mobile {
        (radius::R_12, typo::BODY.size, row::ROW_TOUCH)
    } else {
        (radius::R_3, NOTICE_TEXT, row::ROW_XS)
    };
    let alert = notice.status == Status::Error;
    hrow(space::SP_2)
        .flex_none()
        .m(px(space::SP_2))
        .py(px(space::SP_2))
        .px(px(space::SP_3))
        .rounded(px(corner))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_1)
        .when(alert, |v| v.role(AccessibilityRole::Alert))
        .label(notice.text.clone())
        .child(state_glyph(notice.status))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(body(notice.text.clone(), color::FG).text_size(px(size)))
                .child(meta(notice.inputs.clone()).text_color(color::FG_MUTED)),
        )
        .when(notice.dismiss, |v| {
            v.child(
                button(ButtonKind::Ghost, "Dismiss", None, tap)
                    .flex_none()
                    .on_press(move |_: &PressEvent| on_dismiss()),
            )
        })
}
