//! Window-level tests of the app settings page (`10-settings.md` › App
//! settings rows).

use std::rc::Rc;
use std::sync::mpsc::{Receiver, sync_channel};

use gpui::{AppContext as _, ClipboardItem};

use super::{Harness, ready};
use crate::render::app_settings::NOT_SAVED_SELECTOR;
use crate::render::chrome::SETTINGS_OPEN_SCOPE;
use crate::render::settings::SETTINGS_NO_CONTENT_SELECTOR;
use crate::view::app_settings::Step;
use crate::{AppSettingRow, AppSettings, ScrollSpeed, SettingEdit};

const SIZE: &str = "dev.test.app.size";
const SIZE_DOWN: &str = "chrome:app-setting-decrease:dev.test.app.size";
const SIZE_UP: &str = "chrome:app-setting-increase:dev.test.app.size";
const SIZE_RESET: &str = "chrome:app-setting-reset:dev.test.app.size";
const SIZE_KEY: &str = "chrome:app-setting-key:dev.test.app.size";
const SPEED_UP: &str = "chrome:app-setting-increase:dev.test.app.speed";

/// Capacity of the test edit log.
const EDIT_CAPACITY: usize = 64;

fn size() -> AppSettingRow {
    AppSettingRow::try_new(SIZE, "Size", "Size in points.", (8, 32), 13, 1).expect("row")
}

fn speed() -> AppSettingRow {
    let bounds = (25, 400);
    AppSettingRow::try_new(
        "dev.test.app.speed",
        "Speed",
        "In percent.",
        bounds,
        100,
        25,
    )
    .expect("row")
}

fn settings(size: AppSettingRow, speed: AppSettingRow, not_saved: bool) -> AppSettings {
    let percent = u32::try_from(speed.value()).expect("positive speed");
    let scroll = ScrollSpeed::try_new(percent).expect("nonzero speed");
    AppSettings::new(vec![size, speed], scroll, not_saved)
}

/// The page over `start`, with a host that applies each edit; a value of 20
/// is not saved.
pub(super) fn show(harness: &mut Harness, start: AppSettings) -> Receiver<(String, SettingEdit)> {
    let (edits, seen) = sync_channel(EDIT_CAPACITY);
    let state = harness.cx.new(|_| start.clone());
    harness.view.update(&mut harness.cx, |view, cx| {
        let sink = move |key: &str, edit: SettingEdit, app: &mut gpui::App| {
            edits.try_send((key.to_owned(), edit)).expect("log room");
            let mut rows = state.read(app).rows().to_vec();
            for row in rows.iter_mut().filter(|row| row.key() == key) {
                let value = match edit {
                    SettingEdit::Set(value) => value,
                    SettingEdit::Reset => row.default_value(),
                };
                *row = row.clone().with_value(value);
            }
            let failed = edit == SettingEdit::Set(20);
            let next = settings(rows[0].clone(), rows[1].clone(), failed);
            state.update(app, |state, _| state.clone_from(&next));
            next
        };
        view.set_app_settings(start, Rc::new(sink));
        cx.notify();
    });
    harness.click(SETTINGS_OPEN_SCOPE);
    harness.click("chrome:settings-nav-apps");
    seen
}

fn page(start: AppSettings) -> (Harness, Receiver<(String, SettingEdit)>) {
    let mut harness = Harness::new(ready());
    let seen = show(&mut harness, start);
    (harness, seen)
}

fn edits(seen: &Receiver<(String, SettingEdit)>) -> Vec<(String, SettingEdit)> {
    seen.try_iter().collect()
}

fn set(value: i64) -> Vec<(String, SettingEdit)> {
    vec![(SIZE.to_owned(), SettingEdit::Set(value))]
}

#[test]
fn a_row_needs_ordered_bounds_a_default_inside_and_a_step() {
    let row = |bounds, default, step| AppSettingRow::try_new("k", "t", "d", bounds, default, step);
    assert!(row((8, 32), 13, 1).is_some());
    assert!(row((8, 8), 8, 1).is_some());
    for (case, bounds, default, step) in [
        ("reversed", (32, 8), 13, 1),
        ("below", (8, 32), 7, 1),
        ("above", (8, 32), 33, 1),
        ("no-step", (8, 32), 13, 0),
        ("negative-step", (8, 32), 13, -1),
    ] {
        assert_eq!(row(bounds, default, step), None, "case={case}");
    }
}

#[test]
fn st_50_st_51_a_step_clamps_and_ends_at_the_bounds() {
    for (value, down, up) in [
        (100, Some(75), Some(125)),
        (25, None, Some(50)),
        (400, Some(375), None),
        // A value from the file can be off the step.
        (30, Some(25), Some(55)),
        (390, Some(365), Some(400)),
    ] {
        let row = speed().with_value(value);
        assert_eq!(row.stepped(Step::Decrease), down, "case=down-{value}");
        assert_eq!(row.stepped(Step::Increase), up, "case=up-{value}");
    }
    let last = AppSettingRow::try_new("k", "t", "d", (0, i64::MAX), i64::MAX - 1, 5).expect("row");
    assert_eq!(last.stepped(Step::Increase), Some(i64::MAX));
}

#[test]
fn st_49_the_page_shows_a_row_per_setting_and_none_without_settings() {
    let mut harness = Harness::new(ready());
    harness.click(SETTINGS_OPEN_SCOPE);
    harness.click("chrome:settings-nav-apps");
    assert!(harness.rendered(SETTINGS_NO_CONTENT_SELECTOR));
    let (mut harness, _seen) = page(settings(size(), speed(), false));
    assert!(!harness.rendered(SETTINGS_NO_CONTENT_SELECTOR));
    let json = harness.a11y_json();
    for want in [
        SIZE,
        "Size: 13",
        "Speed: 100",
        "Decrease Size",
        "Increase Size",
        "Decrease Speed",
        "Increase Speed",
    ] {
        assert!(json.contains(want), "case={want}");
    }
    assert!(!json.contains("Reset Size"));
    assert!(!harness.rendered(NOT_SAVED_SELECTOR));
}

#[test]
fn st_52_st_53_a_change_shows_modified_until_reset() {
    let (mut harness, seen) = page(settings(size(), speed(), false));
    harness.click(SIZE_UP);
    assert_eq!(edits(&seen), set(14));
    let json = harness.a11y_json();
    assert!(json.contains("Size: 14") && json.contains("Reset Size"));
    assert!(!json.contains("Reset Speed"), "case=other row");
    harness.click(SIZE_RESET);
    assert_eq!(edits(&seen), [(SIZE.to_owned(), SettingEdit::Reset)]);
    assert!(harness.a11y_json().contains("Size: 13"));
    assert!(!harness.rendered(SIZE_RESET));
    assert_eq!(harness.focused_scope().as_deref(), Some(SIZE_UP));
}

#[test]
fn st_51_st_55_a_button_at_its_bound_does_nothing_and_passes_focus_on() {
    let (mut harness, seen) = page(settings(size().with_value(31), speed(), false));
    harness.click(SIZE_UP);
    assert_eq!(edits(&seen), set(32));
    assert_eq!(harness.focused_scope().as_deref(), Some(SIZE_DOWN));
    harness.click(SIZE_UP);
    assert_eq!(edits(&seen), []);
    let (mut harness, seen) = page(settings(size().with_value(9), speed(), false));
    harness.click(SIZE_DOWN);
    assert_eq!(edits(&seen), set(8));
    assert_eq!(harness.focused_scope().as_deref(), Some(SIZE_UP));
    harness.click(SIZE_DOWN);
    assert_eq!(edits(&seen), []);
}

#[test]
fn st_54_the_keyboard_reaches_and_presses_every_button() {
    let (mut harness, seen) = page(settings(size(), speed(), false));
    harness.tab_to(SIZE_KEY);
    harness.tab_to(SIZE_DOWN);
    harness.press("enter");
    harness.cx.run_until_parked();
    assert_eq!(edits(&seen), set(12));
    assert_eq!(harness.focused_scope().as_deref(), Some(SIZE_DOWN));
    harness.tab_to(SIZE_UP);
    harness.press("space");
    harness.cx.run_until_parked();
    assert_eq!(edits(&seen), set(13));
    harness.press("enter");
    harness.cx.run_until_parked();
    assert_eq!(edits(&seen), set(14));
    harness.tab_to(SIZE_RESET);
    harness.press("enter");
    harness.cx.run_until_parked();
    assert_eq!(edits(&seen), [(SIZE.to_owned(), SettingEdit::Reset)]);
}

#[test]
fn st_56_the_copy_chord_copies_the_focused_key_id() {
    let (mut harness, _seen) = page(settings(size(), speed(), false));
    let copy = if harness.cx.update(|_, app| app.platform_info().is_mac()) {
        "cmd-c"
    } else {
        "ctrl-shift-c"
    };
    let clipboard = |harness: &mut Harness| {
        let item = harness.cx.read_from_clipboard();
        item.and_then(|item| item.text())
    };
    let old = ClipboardItem::new_string("old".to_owned());
    harness.cx.write_to_clipboard(old);
    harness.tab_to(SIZE_UP);
    harness.press(copy);
    assert_eq!(clipboard(&mut harness).as_deref(), Some("old"));
    harness.click(SIZE_KEY);
    assert_eq!(harness.focused_scope().as_deref(), Some(SIZE_KEY));
    harness.press(copy);
    assert_eq!(clipboard(&mut harness).as_deref(), Some(SIZE));
}

#[test]
fn st_61_a_failed_write_keeps_the_value_and_says_so() {
    let (mut harness, _seen) = page(settings(size().with_value(19), speed(), false));
    harness.click(SIZE_UP);
    assert!(harness.rendered(NOT_SAVED_SELECTOR));
    let json = harness.a11y_json();
    assert!(json.contains("Size: 20"));
    assert!(json.contains("Not saved. The change lasts until the deck closes."));
    harness.click(SIZE_UP);
    assert!(!harness.rendered(NOT_SAVED_SELECTOR));
}

/// A change on the page scrolls an already open terminal at the new speed.
#[test]
fn vt_98_a_changed_speed_reaches_an_open_terminal() {
    let mut harness = super::terminal_overlays::focused(0, None);
    let _seen = show(&mut harness, settings(size(), speed(), false));
    for _ in 0..4 {
        harness.click(SPEED_UP);
    }
    harness.click(SETTINGS_OPEN_SCOPE);
    assert_eq!(super::terminal_overlays::wheels_of_one_row(&mut harness), 2);
}
