//! Device-local line draft of one `Input` node.
//!
//! TBD: IME composition and cursor movement need a GPUI input handler; this
//! interim editor appends typed characters, deletes with backspace, and
//! submits with enter.

use gpui::Keystroke;

use super::terminal_input::ChromeChord;

/// Effect of one keystroke on a draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DraftEdit {
    /// Enter: submit the draft.
    Submit,
    /// The draft text changed.
    Changed,
    /// The keystroke is not draft input.
    Ignored,
}

/// Applies `keystroke` to `draft`. A keystroke that is the chrome chord
/// `chord` is never draft input (IN-9).
pub(crate) fn edit_draft(
    draft: &mut String,
    keystroke: &Keystroke,
    chord: Option<ChromeChord>,
) -> DraftEdit {
    let modifiers = &keystroke.modifiers;
    if chord.is_some() || modifiers.control || modifiers.platform || modifiers.function {
        return DraftEdit::Ignored;
    }
    match keystroke.key.as_str() {
        "enter" => DraftEdit::Submit,
        "backspace" => match draft.pop() {
            Some(_) => DraftEdit::Changed,
            None => DraftEdit::Ignored,
        },
        _ => match keystroke.key_char.as_deref() {
            Some(typed) if !typed.is_empty() && !typed.chars().any(char::is_control) => {
                draft.push_str(typed);
                DraftEdit::Changed
            }
            _ => DraftEdit::Ignored,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A keystroke as the platform reports it: `key_char` carries typed text.
    fn key(source: &'static str) -> Keystroke {
        let mut keystroke = Keystroke::parse(source).expect("valid keystroke");
        let plain = !(keystroke.modifiers.control || keystroke.modifiers.platform);
        keystroke.key_char = match keystroke.key.as_str() {
            "space" => Some(" ".to_owned()),
            key if plain && key.chars().count() == 1 => Some(if keystroke.modifiers.shift {
                key.to_uppercase()
            } else {
                key.to_owned()
            }),
            _ => None,
        };
        keystroke
    }

    #[test]
    fn typing_appends_backspace_deletes_and_enter_submits() {
        let mut draft = String::new();
        for source in ["h", "i", "space", "shift-a"] {
            assert_eq!(
                edit_draft(&mut draft, &key(source), None),
                DraftEdit::Changed,
                "case={source}"
            );
        }
        assert_eq!(draft, "hi A");
        assert_eq!(
            edit_draft(&mut draft, &key("backspace"), None),
            DraftEdit::Changed
        );
        assert_eq!(draft, "hi ");
        assert_eq!(
            edit_draft(&mut draft, &key("enter"), None),
            DraftEdit::Submit
        );
        assert_eq!(
            draft, "hi ",
            "submission leaves clearing to the delivery verdict"
        );
    }

    #[test]
    fn alt_enter_still_submits_generic_drafts() {
        let mut draft = "hi".to_owned();
        assert_eq!(
            edit_draft(&mut draft, &key("alt-enter"), None),
            DraftEdit::Submit
        );
        assert_eq!(draft, "hi");
    }

    #[test]
    fn chords_and_empty_backspace_are_not_draft_input() {
        let mut draft = String::new();
        for source in ["ctrl-a", "cmd-v", "backspace", "escape", "left"] {
            assert_eq!(
                edit_draft(&mut draft, &key(source), None),
                DraftEdit::Ignored,
                "case={source}"
            );
        }
        assert_eq!(draft, "");
    }
}
