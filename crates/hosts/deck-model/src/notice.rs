//! Per-instance input-refusal notice state (FB-9 .. FB-15).

use crate::error::DeckInputError;
use crate::input::ViewerInput;

/// Number of input labels a notice keeps (FB-11).
const NOTICE_LABELS: usize = 3;

/// Why inputs were not delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// The worker link is unusable: the `link lost` input-loss copy.
    LinkLost,
    /// The shell refused the input: the input-refusal copy carrying the code.
    Refused {
        /// Stable machine-readable refusal code.
        code: &'static str,
    },
}

/// Not-delivered notice of one instance; it stays until dismissed (FB-13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputNotice {
    kind: NoticeKind,
    count: u32,
    labels: Vec<String>,
    class_tokens: Vec<Option<&'static str>>,
}

impl InputNotice {
    pub(crate) fn new(kind: NoticeKind, label: String, class_token: Option<&'static str>) -> Self {
        Self {
            kind,
            count: 1,
            labels: vec![label],
            class_tokens: vec![class_token],
        }
    }

    /// Folds one more undelivered input into the notice, keeping the last three labels.
    pub(crate) fn record(
        &mut self,
        kind: NoticeKind,
        label: String,
        class_token: Option<&'static str>,
    ) {
        self.kind = kind;
        self.count = self.count.saturating_add(1);
        if self.labels.len() == NOTICE_LABELS {
            self.labels.remove(0);
            self.class_tokens.remove(0);
        }
        self.labels.push(label);
        self.class_tokens.push(class_token);
    }

    /// Reason class of the latest undelivered input.
    pub fn kind(&self) -> NoticeKind {
        self.kind
    }

    /// Number of undelivered inputs.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Labels of the last three undelivered inputs, oldest first.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// IE-60 class tokens of the last three undelivered inputs, parallel to
    /// [`Self::labels`]; `None` when the refusal has no input event class.
    pub fn class_tokens(&self) -> &[Option<&'static str>] {
        &self.class_tokens
    }

    /// Whether more inputs were lost than `labels` names (FB-12).
    pub fn more(&self) -> bool {
        usize::try_from(self.count).map_or(true, |count| count > self.labels.len())
    }
}

/// Maps a routing refusal to a notice kind.
pub(crate) fn notice_kind(error: &DeckInputError) -> NoticeKind {
    match error {
        DeckInputError::LinkUnusable => NoticeKind::LinkLost,
        other => NoticeKind::Refused { code: other.code() },
    }
}

/// Input label per IN-11, IN-12, and IN-21..23.
///
/// TBD: labels for press events are not specified (02-input.md); the node key
/// is the nearest stable name until the spec lands.
pub(crate) fn input_label(input: &ViewerInput) -> String {
    input
        .event()
        .label()
        .unwrap_or_else(|| input.key().to_owned())
}
