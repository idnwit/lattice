//! Not-delivered input notice (FB-9 .. FB-15) rendered inside the pane above its input.

use std::rc::Rc;

use lattice_deck_model::{InputNotice, NoticeKind};
use nsh_core::prelude::*;

use crate::chrome::alert_glyph;
use crate::style::{HAIRLINE, body, hrow, meta};
use crate::tokens::{color, radius, space};

/// Notice copy of 03-feedback.md, Input-loss notices.
///
/// TBD: the exact `<error code>` rendering is open in 03-feedback.md; the
/// stable machine code is shown verbatim until the spec fixes it.
/// TBD: the spec copy is `<n> inputs` with no singular form; it is kept
/// verbatim rather than inventing `1 input`.
pub(crate) fn notice_copy(kind: NoticeKind, count: u32) -> String {
    let head = match kind {
        NoticeKind::LinkLost => "link lost",
        NoticeKind::Refused { code } => code,
    };
    format!("{head} · {count} inputs not delivered · not resent")
}

/// The last three input labels joined per FB-11, with the FB-12 overflow mark.
pub(crate) fn notice_labels(labels: &[String], more: bool) -> String {
    let mut joined = labels.join(" · ");
    if more {
        joined.push_str(" · …");
    }
    joined
}

/// Notice slot above a pane or fragment input: empty when no notice exists.
pub(crate) fn notice_slot(notice: Option<InputNotice>, on_dismiss: Rc<dyn Fn()>) -> AnyElement {
    let Some(notice) = notice else {
        return view().into_element();
    };
    hrow(space::SP_2)
        .flex_none()
        .m(px(space::SP_2))
        .px(px(space::SP_3))
        .py(px(space::SP_2))
        .bg(color::BG_1)
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_3))
        .label("Input not delivered")
        .child(alert_glyph())
        .child(body(notice_copy(notice.kind(), notice.count()), color::FG))
        .child(meta(notice_labels(notice.labels(), notice.more())).text_color(color::FG_MUTED))
        .child(view().flex_1())
        .child(
            view()
                .px(px(space::SP_2))
                .role(AccessibilityRole::Button)
                .label("Dismiss")
                .on_press(move |_: &PressEvent| on_dismiss())
                .child(body("Dismiss", color::FG_MUTED)),
        )
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_lost_copy_matches_the_feedback_spec() {
        assert_eq!(
            notice_copy(NoticeKind::LinkLost, 3),
            "link lost · 3 inputs not delivered · not resent"
        );
    }

    #[test]
    fn refusal_copy_leads_with_the_code() {
        assert_eq!(
            notice_copy(
                NoticeKind::Refused {
                    code: "deck.input_disabled"
                },
                2
            ),
            "deck.input_disabled · 2 inputs not delivered · not resent"
        );
    }

    #[test]
    fn labels_join_with_middle_dots_and_mark_overflow() {
        let labels = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(notice_labels(&labels, false), "a · b · c");
        assert_eq!(notice_labels(&labels, true), "a · b · c · …");
    }
}
