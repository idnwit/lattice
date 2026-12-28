use proptest::prelude::*;

use super::chord::ChordError;
use super::*;

const MAC: Platform = Platform::Mac;
const LINUX: Platform = Platform::Other;

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap_or_else(|_| panic!("{text} parses"))
}

#[test]
fn defaults_follow_the_platform_table() {
    let cases = [
        (Action::NewTab, "⌘T", "Ctrl+Shift+T"),
        (Action::ForceKillTab, "⌘⇧W", "Ctrl+Alt+Shift+W"),
        (Action::OpenInNewWindow, "⌘⇧O", "Ctrl+Shift+O"),
        (Action::ToggleSidebar, "⌘B", "Ctrl+Shift+B"),
        (Action::Settings, "⌘,", "Ctrl+Shift+,"),
        (Action::SelectWorker, "⌘1–9", "Ctrl+Shift+1–9"),
        (Action::Copy, "⌘C", "Ctrl+Shift+C"),
        (Action::Paste, "⌘V", "Ctrl+Shift+V"),
        (Action::ScrollPageUp, "⇧PageUp", "Shift+PageUp"),
        (Action::ScrollPageDown, "⇧PageDown", "Shift+PageDown"),
        (Action::ScrollTop, "⇧Home", "Shift+Home"),
        (Action::ScrollBottom, "⇧End", "Shift+End"),
    ];
    let shortcuts = Shortcuts::default();
    for (action, mac, linux) in cases {
        let got = shortcuts.chord(action, MAC).label(MAC);
        assert_eq!(got, mac, "case={action:?} mac");
        let got = shortcuts.chord(action, LINUX).label(LINUX);
        assert_eq!(got, linux, "case={action:?} linux");
    }
}

#[test]
fn labels_name_keys_and_modifiers() {
    let cases = [
        ("ctrl+alt+enter", "⌃⌥↵", "Ctrl+Alt+Enter"),
        ("alt+left", "⌥←", "Alt+Left"),
        ("f9", "F9", "F9"),
        ("ctrl+plus", "⌃+", "Ctrl++"),
        ("super+shift+space", "⌘⇧Space", "Shift+Super+Space"),
    ];
    for (text, mac, linux) in cases {
        assert_eq!(chord(text).label(MAC), mac, "case={text}");
        assert_eq!(chord(text).label(LINUX), linux, "case={text}");
    }
}

#[test]
fn stored_text_is_parsed_or_refused() {
    let t = |mods, key| Ok(Chord { mods, key });
    let cases = [
        ("ctrl+shift+t", t(Mods::CTRL_SHIFT, Key::Char('t'))),
        ("cmd+t", t(Mods::CMD, Key::Char('t'))),
        ("Ctrl+Shift+T", t(Mods::CTRL_SHIFT, Key::Char('t'))),
        ("super+1-9", t(Mods::CMD, Key::Digits)),
        ("shift+pageup", t(Mods::SHIFT, Key::Named(NamedKey::PageUp))),
        ("f24", t(Mods::NONE, Key::F(24))),
        ("ctrl+plus", t(Mods::CTRL, Key::Char('+'))),
        ("", Err(ChordError)),
        ("ctrl", Err(ChordError)),
        ("ctrl+", Err(ChordError)),
        ("ctrl+ctrl+t", Err(ChordError)),
        ("t+ctrl", Err(ChordError)),
        ("hyper+t", Err(ChordError)),
        ("f25", Err(ChordError)),
        ("ctrl+ ", Err(ChordError)),
    ];
    for (text, want) in cases {
        assert_eq!(Chord::parse(text), want, "case={text:?}");
    }
}

#[test]
fn conflict_table_first_match_decides() {
    use Refusal::{Control, Held, NeedsDigit, Typing};
    use Verdict::{Refused, Saved, Warning};
    let cases = [
        (Action::NewTab, "t", Refused(Typing)),
        (Action::NewTab, "shift+4", Refused(Typing)),
        (Action::NewTab, "shift+space", Refused(Typing)),
        (Action::NewTab, "enter", Refused(Typing)),
        (Action::NewTab, "tab", Refused(Typing)),
        (Action::NewTab, "escape", Refused(Typing)),
        (Action::NewTab, "backspace", Refused(Typing)),
        (Action::NewTab, "up", Refused(Typing)),
        (Action::NewTab, "ctrl+c", Refused(Control)),
        (Action::NewTab, "ctrl+d", Refused(Control)),
        (Action::NewTab, "ctrl+z", Refused(Control)),
        (
            Action::NewTab,
            "ctrl+shift+b",
            Refused(Held("Show or hide sidebar")),
        ),
        (
            Action::NewTab,
            "super+b",
            Refused(Held("Show or hide sidebar")),
        ),
        (
            Action::NewTab,
            "ctrl+shift+3",
            Refused(Held("Worker 1 to 9")),
        ),
        (Action::NewTab, "alt+left", Refused(Held("Move pane focus"))),
        (Action::NewTab, "ctrl+b", Warning),
        (Action::NewTab, "shift+enter", Warning),
        (Action::NewTab, "f9", Warning),
        (Action::NewTab, "alt+t", Warning),
        (Action::NewTab, "ctrl+shift+c", Refused(Held("Copy"))),
        (Action::NewTab, "ctrl+shift+t", Saved),
        (Action::NewTab, "super+k", Saved),
        (Action::NewTab, "ctrl+shift+d", Saved),
        (Action::NewTab, "ctrl+alt+shift+enter", Saved),
        (Action::NewTab, "shift+tab", Refused(Typing)),
        (Action::SelectWorker, "ctrl+alt+1-9", Warning),
        (Action::SelectWorker, "ctrl+1-9", Warning),
        (Action::SelectWorker, "shift+1-9", Refused(Typing)),
        (Action::SelectWorker, "ctrl+alt+k", Refused(NeedsDigit)),
    ];
    for (action, text, want) in cases {
        let got = Shortcuts::default().check(action, chord(text), LINUX);
        assert_eq!(got, want, "case={action:?} {text}");
    }
}

#[test]
fn menu_bar_chords_are_held_on_macos_only_sc_29() {
    let defaults = Shortcuts::default();
    for text in ["super+q", "super+m", "ctrl+super+f"] {
        let on = |platform| defaults.check(Action::NewTab, chord(text), platform);
        let held = Verdict::Refused(Refusal::Held("the menu bar"));
        assert_eq!(on(MAC), held, "{text}");
        assert_eq!(on(LINUX), Verdict::Saved, "{text}");
    }
}

#[test]
fn a_default_of_another_action_is_saved_without_warning_sc_10() {
    let mut shortcuts = Shortcuts::default();
    shortcuts.set(Action::ScrollPageUp, chord("ctrl+alt+u"), LINUX);
    let got = shortcuts.check(Action::NewTab, chord("shift+pageup"), LINUX);
    assert_eq!(got, Verdict::Saved);
}

#[test]
fn resolve_runs_bindings_super_forms_and_reserved_chords() {
    use Resolved::{Action as Run, PaneFocus, Swallow, Worker};
    let defaults = Shortcuts::default();
    let cases = [
        (LINUX, "ctrl+shift+t", Some(Run(Action::NewTab))),
        (LINUX, "super+t", Some(Run(Action::NewTab))),
        (LINUX, "super+shift+w", Some(Run(Action::ForceKillTab))),
        (LINUX, "ctrl+alt+shift+w", Some(Run(Action::ForceKillTab))),
        (LINUX, "ctrl+shift+9", Some(Worker(8))),
        (LINUX, "super+1", Some(Worker(0))),
        (LINUX, "shift+pageup", Some(Run(Action::ScrollPageUp))),
        (LINUX, "super+v", Some(Run(Action::Paste))),
        (LINUX, "super+k", Some(Swallow)),
        (LINUX, "super+shift+enter", Some(Swallow)),
        (LINUX, "alt+left", Some(PaneFocus { forward: false })),
        (LINUX, "alt+right", Some(PaneFocus { forward: true })),
        (LINUX, "ctrl+shift+k", Some(Swallow)),
        (MAC, "ctrl+shift+d", None),
        (LINUX, "ctrl+b", None),
        (MAC, "cmd+t", Some(Run(Action::NewTab))),
        (MAC, "ctrl+shift+t", None),
    ];
    for (platform, text, want) in cases {
        let got = defaults.resolve(chord(text), platform);
        assert_eq!(got, want, "case={platform:?} {text}");
    }
}

#[test]
fn a_rebound_action_frees_super_and_silences_terminal_defaults() {
    let mut shortcuts = Shortcuts::default();
    shortcuts.set(Action::NewTab, chord("f9"), LINUX);
    shortcuts.set(Action::Copy, chord("f5"), LINUX);
    shortcuts.set(Action::ScrollTop, chord("f6"), LINUX);
    let cases = [
        ("f9", Some(Resolved::Action(Action::NewTab))),
        ("ctrl+shift+t", None),
        ("super+t", None),
        ("f5", Some(Resolved::Action(Action::Copy))),
        ("ctrl+shift+c", Some(Resolved::Swallow)),
        ("super+c", Some(Resolved::Swallow)),
        ("shift+home", Some(Resolved::Swallow)),
    ];
    for (text, want) in cases {
        assert_eq!(shortcuts.resolve(chord(text), LINUX), want, "case={text}");
    }
    shortcuts.set(Action::Settings, chord("ctrl+shift+c"), LINUX);
    let got = shortcuts.resolve(chord("ctrl+shift+c"), LINUX);
    assert_eq!(got, Some(Resolved::Action(Action::Settings)));
}

#[test]
fn reset_restores_or_names_the_holder_sc_9() {
    let mut shortcuts = Shortcuts::default();
    shortcuts.set(Action::NewTab, chord("f9"), LINUX);
    shortcuts.set(Action::Settings, chord("super+t"), LINUX);
    let refused = shortcuts.reset(Action::NewTab, LINUX);
    assert_eq!(refused, Err(Refusal::Held("Settings")));
    assert!(shortcuts.is_changed(Action::NewTab));
    assert_eq!(shortcuts.reset(Action::Settings, LINUX), Ok(()));
    assert_eq!(shortcuts.reset(Action::NewTab, LINUX), Ok(()));
    assert!(!shortcuts.any_changed());
}

#[test]
fn reset_all_restores_every_action_and_the_option_key() {
    let mut shortcuts = Shortcuts::default();
    shortcuts.set(Action::NewTab, chord("f9"), LINUX);
    shortcuts.set_option_key(OptionKey::Text);
    assert!(shortcuts.any_changed());
    shortcuts.reset_all();
    assert_eq!(shortcuts, Shortcuts::default());
}

#[test]
fn only_changes_are_stored_sc_19() {
    let mut shortcuts = Shortcuts::default();
    assert!(shortcuts.entries().is_empty());
    shortcuts.set(Action::NewTab, chord("f9"), LINUX);
    shortcuts.set(Action::Paste, chord("ctrl+shift+v"), LINUX);
    shortcuts.set_option_key(OptionKey::Text);
    let want = [
        ("new_tab", "f9".to_owned()),
        ("option_key", "text".to_owned()),
    ];
    assert_eq!(shortcuts.entries(), want);
}

fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn a_bad_stored_entry_falls_back_alone_sc_21() {
    let stored = pairs(&[
        ("new_tab", "f9"),
        ("fly", "f10"),
        ("settings", "what"),
        ("toggle_sidebar", "ctrl+c"),
        ("copy", "f9"),
        ("paste", "shift+1-9"),
        ("option_key", "maybe"),
    ]);
    let (shortcuts, rejected) = Shortcuts::load(&stored, LINUX);
    assert_eq!(shortcuts.entries(), [("new_tab", "f9".to_owned())]);
    let mut names: Vec<&str> = rejected.iter().map(|entry| entry.name.as_str()).collect();
    names.sort_unstable();
    let want = [
        "copy",
        "fly",
        "option_key",
        "paste",
        "settings",
        "toggle_sidebar",
    ];
    assert_eq!(names, want);
}

#[test]
fn stored_swaps_load_in_any_order() {
    let stored = pairs(&[
        ("new_tab", "ctrl+shift+b"),
        ("toggle_sidebar", "ctrl+shift+t"),
    ]);
    let (shortcuts, rejected) = Shortcuts::load(&stored, LINUX);
    assert!(rejected.is_empty(), "{rejected:?}");
    assert_eq!(
        shortcuts.chord(Action::NewTab, LINUX),
        chord("ctrl+shift+b")
    );
}

fn any_key() -> impl Strategy<Value = Key> {
    let chars = any::<char>().prop_filter_map("one printable lowercase", |c| {
        let mut lower = c.to_lowercase();
        let first = lower.next()?;
        let single = lower.next().is_none();
        (single && !first.is_whitespace() && !first.is_control()).then_some(Key::Char(first))
    });
    let named = proptest::sample::select(vec![
        NamedKey::Enter,
        NamedKey::Tab,
        NamedKey::Escape,
        NamedKey::Backspace,
        NamedKey::Delete,
        NamedKey::Insert,
        NamedKey::Up,
        NamedKey::Down,
        NamedKey::Left,
        NamedKey::Right,
        NamedKey::Home,
        NamedKey::End,
        NamedKey::PageUp,
        NamedKey::PageDown,
        NamedKey::Space,
    ]);
    prop_oneof![
        chars,
        named.prop_map(Key::Named),
        (1_u8..=24).prop_map(Key::F),
        Just(Key::Digits),
    ]
}

proptest! {
    #[test]
    fn parse_reads_back_what_format_writes(
        ctrl in any::<bool>(),
        alt in any::<bool>(),
        shift in any::<bool>(),
        cmd in any::<bool>(),
        key in any_key(),
    ) {
        let chord = Chord { mods: Mods { ctrl, alt, shift, cmd }, key };
        prop_assert_eq!(Chord::parse(&chord.to_string()), Ok(chord));
    }

    #[test]
    fn parse_never_panics(text in ".{0,40}") {
        let _ignored = Chord::parse(&text);
    }
}
