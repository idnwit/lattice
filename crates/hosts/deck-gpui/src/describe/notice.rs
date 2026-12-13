//! Not-delivered input notice copy (FB-9 .. FB-15).

use lattice_deck_model::{InputNotice, NoticeKind};
use lattice_workspace::InstanceId;

/// Renderable notice of one instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoticeDesc {
    /// Instance whose notice `Dismiss` clears.
    pub(crate) instance: InstanceId,
    /// Notice copy of the FB input-loss table.
    pub(crate) copy: String,
    /// Last three input labels (FB-11, FB-12).
    pub(crate) labels: String,
}

impl NoticeDesc {
    /// Describes `notice` of `instance`.
    pub(crate) fn new(instance: &InstanceId, notice: &InputNotice) -> Self {
        Self {
            instance: instance.clone(),
            copy: notice_copy(notice.kind(), notice.count()),
            labels: notice_labels(notice.labels(), notice.more()),
        }
    }
}

/// Notice copy of 03-feedback.md, Input-loss notices.
///
/// TBD: the exact `<error code>` rendering is open in 03-feedback.md; the
/// stable machine code is shown verbatim until the spec fixes it.
/// TBD: the spec copy is `<n> inputs` with no singular form; it is kept
/// verbatim rather than inventing `1 input`.
fn notice_copy(kind: NoticeKind, count: u32) -> String {
    let head = match kind {
        NoticeKind::LinkLost => "link lost",
        NoticeKind::Refused { code } => code,
    };
    format!("{head} · {count} inputs not delivered · not resent")
}

/// The last three input labels joined per FB-11, with the FB-12 overflow mark.
fn notice_labels(labels: &[String], more: bool) -> String {
    let mut joined = labels.join(" · ");
    if more {
        joined.push_str(" · …");
    }
    joined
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
