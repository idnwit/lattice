//! Window-level tests of the Keyboard page (`11-shortcuts.md` › Editing).

use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use gpui::{Modifiers, MouseButton, OperatingSystem, PlatformInfo, PlatformTarget};

use super::{Harness, ready};
use crate::fixtures::{FIXTURE_PROJECT, IIDS, session_of, tab_of, workspace_of};
use crate::render::chrome::{RAIL_WORKERS_TOGGLE_SCOPE, SETTINGS_OPEN_SCOPE};
use crate::render::destructive_confirm::OVERLAY_SELECTOR as KILL_OVERLAY_SELECTOR;
use crate::render::keyboard_settings::{
    MESSAGE_SELECTOR, NOT_SAVED_SELECTOR, OPTION_CHANGE_SCOPE, OPTION_RESET_SCOPE, RESET_ALL_SCOPE,
};
use crate::render::settings::SETTINGS_VIEW_SELECTOR;
use crate::shortcuts::{Action, OptionKey, Platform};
use crate::view::recorder::{CANCEL_SCOPE, RECORDER_SCOPE, USE_SCOPE};

const CHANGE_SIDEBAR: &str = "chrome:shortcut-change:toggle_sidebar";
const RESET_SIDEBAR: &str = "chrome:shortcut-reset:toggle_sidebar";
const CHANGE_NEW_TAB: &str = "chrome:shortcut-change:new_tab";
const RESET_NEW_TAB: &str = "chrome:shortcut-reset:new_tab";

/// Capacity of the test write log.
const WRITE_CAPACITY: usize = 16;

/// The test side of the store: one message per write, and queued verdicts.
struct Writes {
    seen: Receiver<()>,
    verdicts: SyncSender<bool>,
}

impl Writes {
    fn count(&self) -> usize {
        self.seen.try_iter().count()
    }

    fn fail_next(&self) {
        self.verdicts
            .try_send(false)
            .expect("verdict queue has room");
    }
}

fn keyboard_page() -> (Harness, Writes) {
    let mut fixture = ready();
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
    )]));
    let mut harness = Harness::new(fixture);
    let (wrote, seen) = sync_channel(WRITE_CAPACITY);
    let (verdicts, verdict) = sync_channel(WRITE_CAPACITY);
    let writes = Writes { seen, verdicts };
    harness.view.update(&mut harness.cx, |view, cx| {
        view.set_shortcut_store(Rc::new(move |_| {
            wrote.try_send(()).expect("write log has room");
            verdict.try_recv().unwrap_or(true)
        }));
        cx.notify();
    });
    harness.cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Linux,
        target: PlatformTarget::Native,
    });
    harness.click(SETTINGS_OPEN_SCOPE);
    harness.click("chrome:settings-nav-keyboard");
    (harness, writes)
}

fn stored(harness: &Harness) -> Vec<(&'static str, String)> {
    harness
        .view
        .read_with(&harness.cx, |view, _| view.shortcuts().entries())
}

fn entry(action: Action, chord: &str) -> (&'static str, String) {
    (action.id(), chord.to_owned())
}

fn record(harness: &mut Harness, change: &'static str, chord: &'static str) {
    harness.click(change);
    harness.press(chord);
    harness.cx.run_until_parked();
}

#[test]
fn a_recorded_chord_runs_nothing_and_saves_at_once_sc_6_sc_7() {
    let (mut harness, writes) = keyboard_page();
    harness.click(CHANGE_SIDEBAR);
    assert!(harness.rendered(RECORDER_SCOPE));
    assert_eq!(harness.focused_scope().as_deref(), Some(RECORDER_SCOPE));
    // The force-kill chord is held: refused, and it opens nothing.
    harness.press("ctrl-alt-shift-w");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(KILL_OVERLAY_SELECTOR), "case=ran nothing");
    assert!(harness.a11y_json().contains("is used by Force kill tab."));
    assert_eq!(writes.count(), 0);
    // A chord with Super is saved without a warning.
    harness.press("super-u");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(RECORDER_SCOPE));
    assert_eq!(stored(&harness), [entry(Action::ToggleSidebar, "super+u")]);
    assert_eq!(writes.count(), 1);
    assert_eq!(harness.focused_scope().as_deref(), Some(CHANGE_SIDEBAR));
}

#[test]
fn a_program_chord_waits_for_use_anyway_sc_11_sc_12() {
    let (mut harness, writes) = keyboard_page();
    record(&mut harness, CHANGE_SIDEBAR, "ctrl-b");
    assert!(harness.rendered(MESSAGE_SELECTOR));
    let json = harness.a11y_json();
    assert!(
        json.contains(
            "Programs in the terminal stop receiving Ctrl+B. tmux uses it as its main key."
        )
    );
    assert_eq!(harness.focused_scope().as_deref(), Some(CANCEL_SCOPE));
    assert_eq!(writes.count(), 0);
    harness.tab_to(USE_SCOPE);
    harness.press("enter");
    harness.cx.run_until_parked();
    assert_eq!(stored(&harness), [entry(Action::ToggleSidebar, "ctrl+b")]);
    assert!(!harness.rendered(MESSAGE_SELECTOR));
}

#[test]
fn cancel_escape_and_focus_loss_change_nothing() {
    let (mut harness, writes) = keyboard_page();
    record(&mut harness, CHANGE_SIDEBAR, "escape");
    assert!(!harness.rendered(RECORDER_SCOPE), "case=escape");
    assert!(harness.rendered(SETTINGS_VIEW_SELECTOR));
    record(&mut harness, CHANGE_SIDEBAR, "ctrl-b");
    harness.press("escape");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(RECORDER_SCOPE), "case=escape warning");
    record(&mut harness, CHANGE_SIDEBAR, "ctrl-c");
    harness.tab_to(CANCEL_SCOPE);
    harness.press("enter");
    harness.cx.run_until_parked();
    assert!(!harness.rendered(RECORDER_SCOPE), "case=cancel by keyboard");
    harness.click(CHANGE_SIDEBAR);
    harness.click("chrome:settings-nav-keyboard");
    assert!(!harness.rendered(RECORDER_SCOPE), "case=focus loss");
    harness.press("x");
    assert_eq!((stored(&harness).len(), writes.count()), (0, 0));
}

#[test]
fn reset_names_the_holder_of_the_default_sc_8_sc_9() {
    let (mut harness, _writes) = keyboard_page();
    record(&mut harness, CHANGE_SIDEBAR, "super-u");
    record(&mut harness, CHANGE_NEW_TAB, "super-b");
    harness.click(RESET_NEW_TAB);
    assert!(!harness.rendered(MESSAGE_SELECTOR), "case=free default");
    record(&mut harness, CHANGE_NEW_TAB, "ctrl-shift-b");
    harness.click(RESET_SIDEBAR);
    assert!(
        harness
            .a11y_json()
            .contains("Ctrl+Shift+B is used by New tab.")
    );
    harness.press("escape");
    harness.cx.run_until_parked();
    harness.click(RESET_ALL_SCOPE);
    assert!(stored(&harness).is_empty());
    assert!(!harness.rendered(RESET_ALL_SCOPE));
}

#[test]
fn a_failed_write_keeps_the_binding_and_shows_an_error_sc_20() {
    let (mut harness, writes) = keyboard_page();
    writes.fail_next();
    record(&mut harness, CHANGE_SIDEBAR, "super-u");
    assert!(harness.rendered(NOT_SAVED_SELECTOR));
    let chord = harness.view.read_with(&harness.cx, |view, _| {
        view.shortcuts()
            .chord(Action::ToggleSidebar, Platform::Other)
    });
    assert_eq!(chord.to_string(), "super+u");
    record(&mut harness, CHANGE_NEW_TAB, "super-y");
    assert!(
        !harness.rendered(NOT_SAVED_SELECTOR),
        "case=next write works"
    );
}

#[test]
fn the_option_row_shows_on_macos_only_sc_18() {
    let (mut harness, _writes) = keyboard_page();
    assert!(!harness.rendered(OPTION_CHANGE_SCOPE));
    harness.cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Mac,
        target: PlatformTarget::Native,
    });
    harness.view.update(&mut harness.cx, |_, cx| cx.notify());
    harness.cx.run_until_parked();
    harness.click(OPTION_CHANGE_SCOPE);
    let option = harness
        .view
        .read_with(&harness.cx, |view, _| view.shortcuts().option_key());
    assert_eq!(option, OptionKey::Text);
}

#[test]
fn page_labels_follow_the_live_bindings_sc_17() {
    let (mut harness, _writes) = keyboard_page();
    let json = harness.a11y_json();
    for text in [
        "New tab: Ctrl+Shift+T",
        "Worker 1 to 9: Ctrl+Shift+1–9",
        "Scroll to bottom: Shift+End",
        "Change New tab shortcut",
    ] {
        assert!(
            json.contains(&format!("\"{text}\"")),
            "missing {text} aria={json}"
        );
    }
    record(&mut harness, CHANGE_NEW_TAB, "super-y");
    let json = harness.a11y_json();
    assert!(json.contains("\"New tab: Super+Y\""), "aria={json}");
    assert!(json.contains("\"Reset New tab shortcut\""), "aria={json}");
}

const CHANGE_WORKER: &str = "chrome:shortcut-change:select_worker";

fn use_anyway(harness: &mut Harness) {
    harness.click(USE_SCOPE);
}

#[test]
fn worker_slots_rebind_by_pressing_a_digit_sc_4() {
    let (mut harness, _writes) = keyboard_page();
    record(&mut harness, CHANGE_WORKER, "ctrl-alt-2");
    use_anyway(&mut harness);
    assert_eq!(
        stored(&harness),
        [entry(Action::SelectWorker, "ctrl+alt+1-9")]
    );
    // Linux clears Shift from a digit typed with it held: the default.
    harness.click(CHANGE_WORKER);
    let held = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };
    harness.cx.simulate_modifiers_change(held);
    harness.press("ctrl-2");
    harness.cx.run_until_parked();
    assert!(stored(&harness).is_empty(), "{:?}", stored(&harness));
}

/// A press and release with a frame between, as a real pointer gives.
fn slow_click(harness: &mut Harness, selector: &'static str) {
    let at = harness
        .cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"))
        .center();
    let button = MouseButton::Left;
    harness
        .cx
        .simulate_mouse_down(at, button, Modifiers::none());
    harness.cx.run_until_parked();
    harness.cx.simulate_mouse_up(at, button, Modifiers::none());
    harness.cx.run_until_parked();
}

#[test]
fn the_first_click_on_another_row_works_while_a_line_is_open() {
    let (mut harness, _writes) = keyboard_page();
    record(&mut harness, CHANGE_NEW_TAB, "ctrl-b");
    slow_click(&mut harness, CHANGE_SIDEBAR);
    let json = harness.a11y_json();
    assert!(
        json.contains("Show or hide sidebar: Press keys"),
        "case=change"
    );
    harness.press("super-u");
    harness.cx.run_until_parked();
    record(&mut harness, CHANGE_NEW_TAB, "ctrl-c");
    slow_click(&mut harness, RESET_SIDEBAR);
    assert!(stored(&harness).is_empty(), "case=reset");
}

#[test]
fn a_press_released_elsewhere_ends_the_edit() {
    let (mut harness, _writes) = keyboard_page();
    record(&mut harness, CHANGE_NEW_TAB, "ctrl-b");
    let at = harness
        .cx
        .debug_bounds(CHANGE_SIDEBAR)
        .expect("button")
        .center();
    let away = gpui::point(gpui::px(2.0), gpui::px(2.0));
    let button = MouseButton::Left;
    harness
        .cx
        .simulate_mouse_down(at, button, Modifiers::none());
    harness.cx.run_until_parked();
    harness
        .cx
        .simulate_mouse_up(away, button, Modifiers::none());
    harness.cx.run_until_parked();
    assert!(!harness.rendered(MESSAGE_SELECTOR));
}

#[test]
fn modified_tab_and_escape_chords_run_outside_a_terminal() {
    for chord in ["ctrl-escape", "ctrl-tab", "shift-escape"] {
        let (mut harness, _writes) = keyboard_page();
        record(&mut harness, CHANGE_SIDEBAR, chord);
        use_anyway(&mut harness);
        harness.press("cmd-,");
        harness.cx.run_until_parked();
        assert!(!harness.rendered(RAIL_WORKERS_TOGGLE_SCOPE), "case={chord}");
        harness.press(chord);
        harness.cx.run_until_parked();
        assert!(harness.rendered(RAIL_WORKERS_TOGGLE_SCOPE), "case={chord}");
    }
}

#[test]
fn reset_all_and_the_option_reset_keep_keyboard_focus() {
    let (mut harness, _writes) = keyboard_page();
    record(&mut harness, CHANGE_SIDEBAR, "super-u");
    harness.click(RESET_ALL_SCOPE);
    assert_eq!(harness.focused_scope().as_deref(), Some(CHANGE_NEW_TAB));
    harness.cx.set_platform_info(PlatformInfo {
        os: OperatingSystem::Mac,
        target: PlatformTarget::Native,
    });
    harness.view.update(&mut harness.cx, |_, cx| cx.notify());
    harness.cx.run_until_parked();
    harness.click(OPTION_CHANGE_SCOPE);
    harness.click(OPTION_RESET_SCOPE);
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(OPTION_CHANGE_SCOPE)
    );
}

#[test]
fn recording_ends_when_the_window_loses_focus() {
    let (mut harness, _writes) = keyboard_page();
    harness.cx.update(|window, _| window.activate_window());
    harness.cx.run_until_parked();
    harness.click(CHANGE_SIDEBAR);
    harness.cx.deactivate_window();
    harness.cx.run_until_parked();
    assert!(!harness.rendered(RECORDER_SCOPE));
}

fn centre(harness: &mut Harness, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    let bounds = harness.cx.debug_bounds(selector);
    bounds
        .unwrap_or_else(|| panic!("{selector} is rendered"))
        .center()
}

/// Presses `button` on `selector` and releases it at `release`, if given.
fn pointer(
    harness: &mut Harness,
    button: MouseButton,
    selector: &'static str,
    release: Option<gpui::Point<gpui::Pixels>>,
) {
    let at = centre(harness, selector);
    harness
        .cx
        .simulate_mouse_down(at, button, Modifiers::none());
    harness.cx.run_until_parked();
    if let Some(release) = release {
        harness
            .cx
            .simulate_mouse_up(release, button, Modifiers::none());
        harness.cx.run_until_parked();
    }
}

#[test]
fn every_release_that_clicks_nothing_ends_the_edit_sc_6() {
    let outside = gpui::point(gpui::px(-20.0), gpui::px(-20.0));
    let cases = [
        ("right", MouseButton::Right, None),
        ("middle", MouseButton::Middle, None),
        ("left outside", MouseButton::Left, Some(outside)),
        ("right outside", MouseButton::Right, Some(outside)),
    ];
    for chord in [None, Some("ctrl-b")] {
        for (case, button, release) in cases {
            let (mut harness, _writes) = keyboard_page();
            harness.click(CHANGE_SIDEBAR);
            if let Some(chord) = chord {
                harness.press(chord);
                harness.cx.run_until_parked();
            }
            let release = release.unwrap_or_else(|| centre(&mut harness, CHANGE_NEW_TAB));
            pointer(&mut harness, button, CHANGE_NEW_TAB, Some(release));
            assert!(!harness.rendered(RECORDER_SCOPE), "case={case} {chord:?}");
        }
    }
}

#[test]
fn a_key_is_recorded_while_press_keys_shows_sc_6() {
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let (mut harness, _writes) = keyboard_page();
        harness.click(CHANGE_SIDEBAR);
        // Focus moves to another button and no release ever arrives.
        pointer(&mut harness, button, CHANGE_NEW_TAB, None);
        assert!(
            harness
                .a11y_json()
                .contains("Show or hide sidebar: Press keys")
        );
        harness.press("ctrl-shift-,");
        harness.cx.run_until_parked();
        assert!(
            harness.rendered(SETTINGS_VIEW_SELECTOR),
            "case={button:?} ran"
        );
        let json = harness.a11y_json();
        assert!(json.contains("is used by Settings."), "case={button:?}");
    }
}
