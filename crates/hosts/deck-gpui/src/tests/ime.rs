//! Platform text input against the registered `InputHandler`
//! (`13-input-methods.md`).

use gpui::{
    App, Bounds, InputHandler, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, Window,
};
use lattice_deck_model::{ChromeInput, ShellInput, ShellSurface};
use lattice_input_events::{InputEvent, KeyName};

use super::{Harness, ready, submit, viewer};
use crate::fixtures::{Fixture, terminal_nodes};
use crate::render::add_worker::PASTE_SCOPE;
use crate::render::chrome::ADD_WORKER_OPEN_SCOPE;
use crate::render::ime::COMPOSITION_SELECTOR;
use crate::shortcuts::OptionKey;
use crate::view::ime_handler::DeckInput;

fn terminal() -> Harness {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, terminal_nodes());
    let mut harness = Harness::new(fixture);
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    harness
}

/// Calls the handler registered by the last frame, as a platform does.
fn platform<R>(
    harness: &mut Harness,
    call: impl FnOnce(&mut DeckInput, &mut Window, &mut App) -> R,
) -> R {
    let mut input = harness
        .view
        .update(&mut harness.cx, |view, cx| {
            view.registered_input(cx.entity())
        })
        .expect("a focused text target");
    let result = harness
        .cx
        .update(|window, app| call(&mut input, window, app));
    harness.cx.run_until_parked();
    result
}

fn mark(harness: &mut Harness, text: &str) {
    platform(harness, |input, window, app| {
        input.replace_and_mark_text_in_range(None, text, None, window, app);
    });
}

fn commit(harness: &mut Harness, text: &str) {
    platform(harness, |input, window, app| {
        input.replace_text_in_range(None, text, window, app);
    });
}

fn marked(harness: &mut Harness) -> Option<std::ops::Range<usize>> {
    platform(harness, |input, window, app| {
        input.marked_text_range(window, app)
    })
}

fn key(name: KeyName, shift: bool) -> ShellInput {
    let event = InputEvent::Key {
        name,
        shift,
        ctrl: false,
        alt: false,
        meta: false,
    };
    viewer(ShellSurface::Main, "terminal", event)
}

fn typed(text: &str) -> Vec<ShellInput> {
    text.chars()
        .map(|scalar| key(KeyName::Character(scalar.to_string()), false))
        .collect()
}

fn set_compositor(harness: &mut Harness, compositor: &'static str) {
    harness.view.update(&mut harness.cx, |view, _| {
        view.ime.compositor = Some(compositor);
    });
}

fn set_macos(harness: &mut Harness) {
    harness.cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Mac,
        target: gpui::PlatformTarget::Native,
    });
}

#[test]
fn a_commit_of_many_characters_reaches_the_terminal_once_and_in_order() {
    let mut harness = terminal();
    commit(&mut harness, "Việt 中文 한글");
    assert_eq!(harness.drain(), typed("Việt 中文 한글"));
}

#[test]
fn committed_combining_marks_follow_their_base_letter() {
    let mut harness = terminal();
    commit(&mut harness, "e\u{302}\u{301}");
    assert_eq!(harness.drain(), typed("e\u{302}\u{301}"));
}

#[test]
fn composing_text_is_drawn_and_sent_only_when_committed() {
    let mut harness = terminal();
    mark(&mut harness, "n");
    mark(&mut harness, "ni");
    assert_eq!(marked(&mut harness), Some(0..2));
    assert!(harness.rendered(COMPOSITION_SELECTOR));
    assert_eq!(harness.drain(), []);
    commit(&mut harness, "你");
    assert_eq!(harness.drain(), typed("你"));
    assert_eq!(marked(&mut harness), None);
    assert!(!harness.rendered(COMPOSITION_SELECTOR));
}

#[test]
fn the_candidate_window_sits_at_the_terminal_cursor() {
    let mut harness = terminal();
    mark(&mut harness, "ni");
    let bounds: Bounds<_> = platform(&mut harness, |input, window, app| {
        input.bounds_for_range(0..0, window, app)
    })
    .expect("bounds");
    let surface = harness.cx.debug_bounds("main:terminal").expect("terminal");
    assert!(
        surface.contains(&bounds.origin),
        "{bounds:?} in {surface:?}"
    );
    assert!(bounds.size.width > gpui::px(0.0) && bounds.size.height > gpui::px(0.0));
}

#[test]
fn a_cancelled_composition_sends_nothing() {
    let mut harness = terminal();
    mark(&mut harness, "ni");
    mark(&mut harness, "");
    assert_eq!(marked(&mut harness), None);
    mark(&mut harness, "ni");
    // Linux cancels by replacing the marked range with nothing.
    platform(&mut harness, |input, window, app| {
        input.replace_text_in_range(Some(0..2), "", window, app);
    });
    assert_eq!(marked(&mut harness), None);
    assert_eq!(harness.drain(), []);
}

#[test]
fn keys_and_chords_belong_to_the_input_method_while_composing() {
    let mut harness = terminal();
    mark(&mut harness, "ni");
    harness
        .cx
        .simulate_keystrokes("backspace enter left ctrl-c ctrl-shift-v ctrl-shift-b tab");
    assert_eq!(harness.drain(), []);
    assert_eq!(marked(&mut harness), Some(0..2));
    commit(&mut harness, "x");
    harness.cx.simulate_keystrokes("backspace");
    let mut want = typed("x");
    want.push(key(KeyName::Backspace, false));
    assert_eq!(harness.drain(), want);
}

#[test]
fn a_one_byte_wayland_commit_replaces_the_composition() {
    let mut harness = terminal();
    set_compositor(&mut harness, "Wayland");
    mark(&mut harness, "n");
    harness.cx.simulate_keystrokes("space");
    assert_eq!(harness.drain(), typed(" "));
    assert_eq!(marked(&mut harness), None);
}

/// Elsewhere commits are inserted, so such a key is the user's own.
#[test]
fn a_key_an_input_method_passes_on_follows_the_composed_text() {
    let mut harness = terminal();
    set_compositor(&mut harness, "X11");
    mark(&mut harness, "ni");
    harness.cx.simulate_keystrokes("space");
    assert_eq!(harness.drain(), typed("ni "));
    assert_eq!(marked(&mut harness), None);
}

/// A dead key's composed letter stands for the accent being composed.
#[test]
fn a_dead_key_result_replaces_the_accent_on_every_backend() {
    let mut harness = terminal();
    set_compositor(&mut harness, "X11");
    mark(&mut harness, "\u{b4}");
    harness.cx.simulate_input("\u{e9}");
    assert_eq!(harness.drain(), typed("\u{e9}"));
}

#[test]
fn escape_reaching_the_deck_drops_the_composition() {
    let mut harness = terminal();
    mark(&mut harness, "ni");
    harness.cx.simulate_keystrokes("escape");
    assert_eq!(marked(&mut harness), None);
    assert_eq!(harness.drain(), []);
}

#[test]
fn an_accepted_composition_is_sent_once() {
    let mut harness = terminal();
    mark(&mut harness, "한");
    for _ in 0..2 {
        platform(&mut harness, |input, window, app| {
            input.unmark_text(window, app)
        });
    }
    assert_eq!(harness.drain(), typed("한"));
}

#[test]
fn losing_focus_drops_the_composition() {
    let mut harness = terminal();
    mark(&mut harness, "ni");
    harness.cx.update(|window, app| window.blur(app));
    harness.sync();
    assert!(!harness.rendered(COMPOSITION_SELECTOR));
    harness.click("header:placement-0");
    assert_eq!(marked(&mut harness), None);
    assert_eq!(harness.drain(), []);
}

/// IBus Bamboo's backspace modes rewrite with forwarded `Backspace` keys.
#[test]
fn a_telex_rewrite_keeps_backspaces_and_commits_in_order() {
    let mut harness = terminal();
    harness.cx.simulate_input("a");
    harness.cx.simulate_keystrokes("backspace");
    commit(&mut harness, "â");
    let mut want = typed("a");
    want.push(key(KeyName::Backspace, false));
    want.extend(typed("â"));
    assert_eq!(harness.drain(), want);
}

/// Fcitx5 Unikey composes a word and commits it when a key ends it.
#[test]
fn a_telex_word_composed_in_place_is_committed_once() {
    let mut harness = terminal();
    for step in ["t", "ti", "tie", "tiê", "tiên", "tiêng", "tiếng"] {
        mark(&mut harness, step);
    }
    commit(&mut harness, "tiếng");
    harness.cx.simulate_keystrokes("space");
    assert_eq!(harness.drain(), typed("tiếng "));
}

#[test]
fn plain_typing_is_delivered_once_on_every_platform() {
    let mut harness = terminal();
    harness.cx.simulate_input("ab");
    assert_eq!(harness.drain(), typed("ab"));
    set_macos(&mut harness);
    harness.cx.simulate_input("cd ");
    harness.cx.simulate_keystrokes("shift-e");
    let mut want = typed("cd ");
    want.push(key(KeyName::Character("E".to_owned()), true));
    assert_eq!(harness.drain(), want);
}

/// Some layouts type a letter and its combining mark with one key.
#[test]
fn one_key_typing_several_scalars_sends_all_of_them() {
    let mut harness = terminal();
    harness.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Modifiers::none(),
            key: "a".to_owned(),
            key_char: Some("a\u{301}".to_owned()),
        },
        is_held: false,
        prefer_character_input: false,
    });
    // The test platform inserts no text itself; X11 and Wayland insert the
    // `key_char` of a key the view did not consume.
    commit(&mut harness, "a\u{301}");
    assert_eq!(harness.drain(), typed("a\u{301}"));
}

#[test]
fn a_viewer_field_takes_commits_and_shows_the_composition() {
    let mut harness = Harness::new(ready());
    harness.click("main:field");
    mark(&mut harness, "ti");
    assert!(harness.rendered(COMPOSITION_SELECTOR));
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(harness.drain(), []);
    commit(&mut harness, "tiếng\n");
    harness.cx.simulate_input(" a");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(harness.drain(), [submit("tiếng a")]);
}

#[test]
fn a_viewer_field_on_macos_types_each_character_once() {
    let mut harness = Harness::new(ready());
    set_macos(&mut harness);
    harness.click("main:field");
    harness.cx.simulate_input("hi");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(harness.drain(), [submit("hi")]);
}

#[test]
fn a_dialog_field_takes_commits() {
    let mut harness = Harness::new(Fixture::new(&[(0, Some("running"))]));
    harness.click(ADD_WORKER_OPEN_SCOPE);
    mark(&mut harness, "ni");
    assert!(harness.rendered(COMPOSITION_SELECTOR));
    commit(&mut harness, "你好");
    let draft = harness
        .view
        .update(&mut harness.cx, |view, _| view.draft(PASTE_SCOPE));
    assert_eq!(draft.as_deref(), Some("你好"));
}

/// Option as Alt must not be taken by a macOS input source (SC-18).
#[test]
fn option_as_alt_bypasses_the_input_method() {
    let mut harness = terminal();
    set_macos(&mut harness);
    let prefers = |harness: &mut Harness| {
        platform(harness, |input, window, app| {
            input.prefers_ime_for_printable_keys(window, app)
        })
    };
    assert!(prefers(&mut harness));
    harness.cx.simulate_modifiers_change(Modifiers::alt());
    assert!(!prefers(&mut harness), "Option is Alt by default");
    harness.view.update(&mut harness.cx, |view, cx| {
        view.set_option_key(OptionKey::Text, cx);
    });
    harness.cx.run_until_parked();
    assert!(prefers(&mut harness), "Option composes text");
}

/// A dead key that cannot combine: the platform commits the accent and then
/// delivers the key, in one event.
fn cancel_dead_key(harness: &mut Harness, key: &'static str) {
    mark(harness, "\u{b4}");
    platform(harness, |input, window, app| {
        input.replace_text_in_range(None, "\u{b4}", window, app);
        let keystroke = Keystroke::parse(key).expect("valid keystroke");
        window.dispatch_keystroke(keystroke, app);
    });
}

#[test]
fn escape_backspace_and_enter_after_a_dead_key_drop_the_accent() {
    let cases = [
        ("escape", KeyName::Escape),
        ("backspace", KeyName::Backspace),
        ("enter", KeyName::Enter),
    ];
    for (source, name) in cases {
        let mut harness = terminal();
        cancel_dead_key(&mut harness, source);
        assert_eq!(harness.drain(), [key(name, false)], "case={source}");
    }
}

#[test]
fn a_key_that_cannot_combine_follows_its_accent() {
    let mut harness = terminal();
    cancel_dead_key(&mut harness, "x");
    assert_eq!(harness.drain(), typed("\u{b4}x"));
    cancel_dead_key(&mut harness, "left");
    let mut want = typed("\u{b4}");
    want.push(key(KeyName::ArrowLeft, false));
    assert_eq!(harness.drain(), want);
}

#[test]
fn an_accent_no_key_follows_is_still_sent() {
    let mut harness = terminal();
    mark(&mut harness, "\u{b4}");
    commit(&mut harness, "\u{b4}");
    assert_eq!(harness.drain(), typed("\u{b4}"));
}

fn stroke(modifiers: Modifiers, key: &str, key_char: Option<&str>) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char: key_char.map(str::to_owned),
    }
}

fn down(harness: &mut Harness, keystroke: Keystroke, is_held: bool) {
    harness.cx.simulate_event(KeyDownEvent {
        keystroke,
        is_held,
        prefer_character_input: false,
    });
    harness.cx.run_until_parked();
}

fn up(harness: &mut Harness, keystroke: Keystroke) {
    harness.cx.simulate_event(KeyUpEvent { keystroke });
    harness.cx.run_until_parked();
}

/// US-International `'`: the preedit, then the dead key itself.
fn compose_dead_acute(harness: &mut Harness) {
    mark(harness, "\u{b4}");
    down(harness, stroke(Modifiers::none(), "'", None), false);
}

fn chord(name: &str, ctrl: bool, alt: bool) -> ShellInput {
    let event = InputEvent::Key {
        name: KeyName::Character(name.to_owned()),
        shift: false,
        ctrl,
        alt,
        meta: false,
    };
    viewer(ShellSurface::Main, "terminal", event)
}

/// xkb composes `'` and `Ctrl+C` into a `\u{107}` that still carries `ctrl`.
fn composed(modifiers: Modifiers, name: &str, text: &str) -> Keystroke {
    stroke(modifiers, name, Some(text))
}

#[test]
fn a_chord_that_composed_with_a_dead_key_acts_at_its_press() {
    let mut harness = terminal();
    compose_dead_acute(&mut harness);
    up(&mut harness, stroke(Modifiers::none(), "'", None));
    let press = composed(Modifiers::control(), "cacute", "\u{107}");
    down(&mut harness, press, false);
    assert_eq!(marked(&mut harness), None);
    assert_eq!(harness.drain(), [chord("c", true, false)]);
    up(&mut harness, stroke(Modifiers::control(), "c", None));
    harness.cx.simulate_keystrokes("enter backspace");
    let want = [key(KeyName::Enter, false), key(KeyName::Backspace, false)];
    assert_eq!(harness.drain(), want);
}

#[test]
fn a_key_that_follows_a_composed_chord_quickly_keeps_both() {
    let mut harness = terminal();
    compose_dead_acute(&mut harness);
    let press = composed(Modifiers::control(), "cacute", "\u{107}");
    down(&mut harness, press, false);
    down(&mut harness, stroke(Modifiers::control(), "d", None), false);
    up(&mut harness, stroke(Modifiers::control(), "d", None));
    up(&mut harness, stroke(Modifiers::control(), "c", None));
    let want = [chord("c", true, false), chord("d", true, false)];
    assert_eq!(harness.drain(), want);
}

#[test]
fn the_release_of_an_earlier_key_sends_no_chord() {
    let mut harness = terminal();
    compose_dead_acute(&mut harness);
    let press = composed(Modifiers::alt(), "cacute", "\u{107}");
    down(&mut harness, press, false);
    up(&mut harness, stroke(Modifiers::alt(), "a", Some("a")));
    up(&mut harness, stroke(Modifiers::alt(), "'", None));
    assert_eq!(harness.drain(), [chord("c", false, true)]);
}

/// Recorded on X11 (`us` `intl`): the compose table names many letters by
/// code point, so only the composed character tells the key.
#[test]
fn a_composed_chord_named_by_code_point_acts_as_its_letter() {
    let cases = [
        (
            "U0107",
            "\u{107}",
            Modifiers::control(),
            chord("c", true, false),
        ),
        (
            "U017A",
            "\u{17a}",
            Modifiers::control(),
            chord("z", true, false),
        ),
        (
            "U017A",
            "\u{17a}",
            Modifiers::alt(),
            chord("z", false, true),
        ),
    ];
    for (name, text, modifiers, want) in cases {
        let mut harness = terminal();
        compose_dead_acute(&mut harness);
        up(&mut harness, stroke(Modifiers::none(), "'", None));
        down(&mut harness, composed(modifiers, name, text), false);
        up(&mut harness, stroke(Modifiers::none(), "c", Some("c")));
        assert_eq!(harness.drain(), [want], "case={name}");
    }
}

/// Only `Space` composes an apostrophe or a quotation mark.
#[test]
fn a_space_chord_that_composed_with_a_dead_key_is_sent() {
    for (name, text) in [("apostrophe", "'"), ("quotedbl", "\"")] {
        let mut harness = terminal();
        compose_dead_acute(&mut harness);
        down(
            &mut harness,
            composed(Modifiers::control(), name, text),
            false,
        );
        assert_eq!(harness.drain(), [chord(" ", true, false)], "case={name}");
    }
}

/// A grave accent is composed by `Space` and by the dead key typed twice, so
/// the chord is dropped rather than guessed.
#[test]
fn a_composed_chord_that_names_no_key_is_dropped() {
    let mut harness = terminal();
    compose_dead_acute(&mut harness);
    down(
        &mut harness,
        composed(Modifiers::control(), "grave", "`"),
        false,
    );
    assert_eq!(marked(&mut harness), None);
    assert_eq!(harness.drain(), []);
}

#[test]
fn a_chord_that_composed_nothing_acts_at_once() {
    let mut harness = terminal();
    compose_dead_acute(&mut harness);
    down(&mut harness, stroke(Modifiers::control(), "c", None), false);
    assert_eq!(marked(&mut harness), None);
    assert_eq!(harness.drain(), [chord("c", true, false)]);
}

/// Composes in the terminal, then lets the deck drop it on its own. The input
/// method still holds the text.
fn dropped(text: &str) -> Harness {
    let mut harness = terminal();
    set_compositor(&mut harness, "X11");
    mark(&mut harness, text);
    harness.cx.update(|window, app| window.blur(app));
    harness.sync();
    harness.click("header:placement-0");
    let _ = harness.drain();
    harness
}

#[test]
fn a_dropped_composition_never_reaches_the_next_target() {
    let mut harness = dropped("tie");
    mark(&mut harness, "tie");
    assert_eq!(marked(&mut harness), None);
    assert!(!harness.rendered(COMPOSITION_SELECTOR));
    commit(&mut harness, "tie");
    assert_eq!(harness.drain(), []);
}

#[test]
fn the_first_word_typed_after_a_drop_is_not_lost() {
    let mut harness = dropped("tie");
    for step in ["tiev", "tievi"] {
        mark(&mut harness, step);
    }
    assert_eq!(marked(&mut harness), Some(0..2));
    commit(&mut harness, "tievi");
    assert_eq!(harness.drain(), typed("vi"));
    mark(&mut harness, "tie");
    commit(&mut harness, "tie");
    assert_eq!(
        harness.drain(),
        typed("tie"),
        "nothing is held after a commit"
    );
}

#[test]
fn a_new_composition_after_a_drop_is_taken_whole() {
    let mut harness = dropped("tie");
    mark(&mut harness, "t");
    mark(&mut harness, "ta");
    commit(&mut harness, "ta");
    assert_eq!(harness.drain(), typed("ta"));
}

#[test]
fn a_key_reaching_the_deck_shows_nothing_is_held() {
    let mut harness = dropped("tie");
    harness.cx.simulate_input("q");
    mark(&mut harness, "tie");
    commit(&mut harness, "tie");
    assert_eq!(harness.drain(), typed("qtie"));
}

/// The composed text went out before the passed-on key, so a later commit of
/// it by the input method is not sent again.
#[test]
fn composed_text_sent_ahead_of_a_key_is_not_sent_twice() {
    let mut harness = terminal();
    set_compositor(&mut harness, "X11");
    mark(&mut harness, "ni");
    harness.cx.simulate_keystrokes("space");
    commit(&mut harness, "ni");
    assert_eq!(harness.drain(), typed("ni "));
}

/// Two terminal panes side by side, the first one focused.
fn two_terminals() -> Harness {
    let mut fixture = Fixture::new(&[(0, Some("running")), (1, Some("running"))]);
    fixture.v1_tree(0, terminal_nodes());
    fixture.v1_tree(1, terminal_nodes());
    let mut harness = Harness::new(fixture);
    harness.click("header:placement-0");
    harness.cx.run_until_parked();
    let _ = harness.drain();
    harness
}

/// A press and release on the second pane, inside the current update.
fn click_at(position: gpui::Point<gpui::Pixels>, window: &mut Window, app: &mut App) {
    let press = MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    };
    window.dispatch_event(PlatformInput::MouseDown(press), app);
    let release = MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: 1,
    };
    window.dispatch_event(PlatformInput::MouseUp(release), app);
}

/// Runs one platform update that calls `before`, clicks the second pane, and
/// calls `after`, all before the next frame. Returns what was sent.
fn click_second_pane(
    harness: &mut Harness,
    before: impl FnOnce(&mut DeckInput, &mut Window, &mut App),
    after: impl FnOnce(&mut DeckInput, &mut Window, &mut App),
) -> Vec<ShellInput> {
    let second = harness
        .cx
        .debug_bounds("pane:placement-1")
        .expect("second pane")
        .center();
    platform(harness, |input, window, app| {
        before(input, window, app);
        click_at(second, window, app);
        after(input, window, app);
    });
    harness.drain()
}

/// The text reached the first pane, and focus did not go back to it.
fn assert_sent_without_focus(sent: &[ShellInput], text: &str) {
    for want in typed(text) {
        assert!(sent.contains(&want), "{want:?} in {sent:?}");
    }
    let first = ShellInput::Chrome(ChromeInput::FocusPlacement {
        placement_id: "placement-0".to_owned(),
    });
    assert!(!sent.contains(&first), "{sent:?}");
}

#[test]
fn a_held_accent_reaches_its_pane_without_taking_focus_back() {
    let mut harness = two_terminals();
    mark(&mut harness, "\u{b4}");
    let sent = click_second_pane(
        &mut harness,
        |input, window, app| input.replace_text_in_range(None, "\u{b4}", window, app),
        |_, _, _| {},
    );
    assert_sent_without_focus(&sent, "\u{b4}");
}

#[test]
fn a_late_commit_reaches_its_pane_without_taking_focus_back() {
    let mut harness = two_terminals();
    let sent = click_second_pane(
        &mut harness,
        |_, _, _| {},
        |input, window, app| input.replace_text_in_range(None, "x", window, app),
    );
    assert_sent_without_focus(&sent, "x");
}
