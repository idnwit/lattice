use gpui::Keystroke;
use lattice_input_events::KeyName;

use super::{Composition, commit_keys, composed_base, draft_text, text_key};

fn character(text: &str) -> KeyName {
    KeyName::Character(text.to_owned())
}

#[test]
fn committed_text_becomes_one_key_per_scalar_with_combining_marks_after_their_base() {
    assert_eq!(
        commit_keys("e\u{302}\u{301} 中"),
        ["e", "\u{302}", "\u{301}", " ", "中"].map(character)
    );
}

#[test]
fn line_breaks_and_tabs_become_keys_and_other_controls_are_dropped() {
    assert_eq!(
        commit_keys("a\n\r\t\u{1b}\u{7f}b"),
        [
            character("a"),
            KeyName::Enter,
            KeyName::Enter,
            KeyName::Tab,
            character("b")
        ]
    );
    assert_eq!(draft_text("a\n\tb\u{1b}"), "ab");
}

#[test]
fn an_update_replaces_a_utf16_range_and_an_empty_result_ends_composing() {
    let first = Composition::update(None, None, "a𝄞c", None).expect("composing");
    assert_eq!((first.len_utf16(), first.selected()), (4, 4..4));
    let second = Composition::update(Some(&first), Some(1..3), "b", Some(1..1)).expect("composing");
    // The selection is given relative to the inserted text.
    assert_eq!((second.text(), second.selected()), ("abc", 2..2));
    assert_eq!(second.slice(1..3), "bc");
    assert_eq!(second.slice(2..99), "c");
    assert_eq!(Composition::update(Some(&second), None, "", None), None);
    assert_eq!(
        Composition::update(Some(&second), Some(0..3), "", None),
        None
    );
}

fn typed(source: &'static str, key_char: Option<&str>) -> Keystroke {
    let mut keystroke = Keystroke::parse(source).expect("valid keystroke");
    keystroke.key_char = key_char.map(str::to_owned);
    keystroke
}

#[test]
fn only_plain_printable_keystrokes_carry_text() {
    assert_eq!(text_key(&typed("shift-a", Some("A"))), Some("A"));
    assert_eq!(text_key(&typed("space", Some(" "))), Some(" "));
    for (source, key_char) in [
        ("ctrl-a", Some("a")),
        ("alt-a", Some("a")),
        ("cmd-a", Some("a")),
        ("enter", Some("\n")),
        ("backspace", None),
        ("a", Some("")),
    ] {
        assert_eq!(text_key(&typed(source, key_char)), None, "case={source}");
    }
}

#[test]
fn a_keysym_name_gives_its_key_only_when_it_tells_it() {
    let cases = [
        ("cacute", Some("c")),
        ("Cacute", Some("c")),
        ("ccedilla", Some("c")),
        ("ohorn", Some("o")),
        ("c", Some("c")),
        ("space", Some("space")),
        ("apostrophe", None),
        ("acute", None),
        ("grave", None),
        ("Greek_alpha", None),
        ("sterling", None),
    ];
    for (name, want) in cases {
        assert_eq!(composed_base(name).as_deref(), want, "case={name}");
    }
}
