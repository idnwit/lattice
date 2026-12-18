//! Window-level tests of the R6 app picker, its tab-bar `+` trigger, and the
//! WS-9 empty-tab action (`docs/specs/ui/08-app-picker.md`).

use lattice_deck_model::{AppPickerEntry, AppPickerFrame, AppPickerTarget, ChromeInput};

use super::{Harness, chrome, ready};
use crate::fixtures::{FIXTURE_PROJECT, Fixture, IIDS, session_of, tab_of, worker, workspace_of};
use crate::render::app_picker::{CLOSE_SCOPE, EMPTY_SELECTOR, entry_scope};
use crate::render::{
    TAB_ADD_SCOPE, TAB_EMPTY_OPEN_SCOPE, TAB_EMPTY_SELECTOR, WORKSPACE_EMPTY_SESSION_OPEN_SCOPE,
    WORKSPACE_EMPTY_SESSION_SELECTOR,
};

const SAMPLE: &str = "dev.lattice.sample";
const OTHER_APP: &str = "dev.lattice.other";
const SAMPLE_ENTRY_SELECTOR: &str = "chrome:app-picker-entry:dev.lattice.sample";
const ADD_SESSION: &str = "project-add-session:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

fn with_entries(mut fixture: Fixture, entries: &[AppPickerEntry]) -> Fixture {
    fixture.model.set_picker_entries(entries.to_vec());
    fixture
}

fn sample_entries() -> Vec<AppPickerEntry> {
    vec![
        AppPickerEntry::new(SAMPLE, "Sample"),
        AppPickerEntry::new(OTHER_APP, "Other"),
    ]
}

fn ready_with_entries() -> Fixture {
    with_entries(ready(), &sample_entries())
}

fn empty_tab_fixture() -> Fixture {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![tab_of("tab-1", "Empty", &[])],
    )]));
    with_entries(fixture, &sample_entries())
}

fn open_from_tab_bar(harness: &mut Harness) {
    harness.drain();
    harness.click(TAB_ADD_SCOPE);
}

#[test]
fn tab_bar_has_debug_selector_and_plus_opens_new_tab_picker() {
    let mut fixture = ready_with_entries();
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
    )]));
    let mut harness = Harness::new(fixture);
    assert!(
        harness.rendered("chrome:tab-bar"),
        "case=tab-bar-debug-selector"
    );
    assert!(harness.rendered(TAB_ADD_SCOPE), "case=plus-action");
    harness.drain();

    harness.click(TAB_ADD_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAppPicker(
            AppPickerTarget::new_tab("session-1")
        ))],
        "case=one-open-new-tab-command"
    );
    assert!(
        harness.rendered("chrome:app-picker-overlay"),
        "case=picker-overlay"
    );
    assert!(
        harness.rendered(SAMPLE_ENTRY_SELECTOR),
        "case=sample-entry-rendered"
    );
    let model_frame = harness
        .model
        .read_with(&harness.cx, |model, _| model.shell_frame());
    let AppPickerFrame::Open(dialog) = model_frame.app_picker() else {
        panic!("expected open picker");
    };
    assert_eq!(dialog.target().session(), Some("session-1"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(entry_scope(SAMPLE).as_str()),
        "case=focus-first-entry"
    );
}

fn project_with_empty_workspace_fixture() -> Fixture {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    fixture.ingest_workspace(&workspace_of(Vec::new()));
    with_entries(fixture, &sample_entries())
}

#[test]
fn created_session_leads_to_picker_and_app_creation() {
    let mut harness = Harness::new(project_with_empty_workspace_fixture());
    harness.drain();
    harness.click(ADD_SESSION);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitSessionCreate {
            worker: worker(),
            project: FIXTURE_PROJECT.to_owned(),
        })],
        "case=session-create-command"
    );
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_session_create_succeeded(&worker(), FIXTURE_PROJECT);
        model
            .ingest_workspace(
                &worker(),
                &workspace_of(vec![session_of(
                    "s-new",
                    FIXTURE_PROJECT,
                    "Untitled",
                    Vec::new(),
                )]),
            )
            .expect("confirmed workspace");
    });
    harness.sync();
    assert!(
        harness.rendered("session-selected:s-new"),
        "case=new-session-selected"
    );
    assert!(
        harness.rendered(WORKSPACE_EMPTY_SESSION_SELECTOR),
        "case=ws52-empty-session"
    );
    assert!(!harness.rendered("chrome:tab-bar"), "case=ws52-no-tab-bar");
    assert!(
        harness.rendered(WORKSPACE_EMPTY_SESSION_OPEN_SCOPE),
        "case=ws53-open-app-action"
    );
    harness.drain();
    harness.click(WORKSPACE_EMPTY_SESSION_OPEN_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAppPicker(
            AppPickerTarget::new_tab("s-new")
        ))],
        "case=empty-session-opens-picker"
    );
    assert!(harness.rendered("chrome:app-picker-overlay"));
    harness.click(SAMPLE_ENTRY_SELECTOR);
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::SubmitAppPickerEntry {
            app: SAMPLE.to_owned()
        })),
        "case=picker-submits-app"
    );
    assert!(harness.rendered("chrome:app-picker-pending"));
}

#[test]
fn picker_and_shared_buttons_expose_aria_semantics() {
    let mut harness = Harness::new(empty_tab_fixture());
    harness.sync();
    let json = harness.a11y_json();
    assert!(
        json.contains("Open in this pane"),
        "case=button-label aria={json}"
    );
    assert!(
        json.contains("\"role\": \"Button\""),
        "case=button-role aria={json}"
    );

    let mut harness = Harness::new(ready_with_entries());
    open_from_tab_bar(&mut harness);
    let json = harness.a11y_json();
    assert!(json.contains("Open app"), "case=dialog-label aria={json}");
    assert!(
        json.contains("\"role\": \"Dialog\""),
        "case=dialog-role aria={json}"
    );
    harness.click(SAMPLE_ENTRY_SELECTOR);
    harness.drain();
    let json = harness.a11y_json();
    assert!(
        json.contains("disabled · opening app…"),
        "case=disabled-reason aria={json}"
    );
    assert!(
        json.contains("Sample · disabled"),
        "case=disabled-label aria={json}"
    );
}

#[test]
fn empty_picker_shows_ap4_empty_state_and_escape_closes() {
    let mut harness = Harness::new(ready());
    harness.drain();
    harness.click(TAB_ADD_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAppPicker(
            AppPickerTarget::new_tab("session-1")
        ))],
        "case=open-command"
    );
    assert!(harness.rendered(EMPTY_SELECTOR), "case=empty-state");
    assert!(!harness.rendered(SAMPLE_ENTRY_SELECTOR), "case=no-entry");
    assert!(harness.rendered(CLOSE_SCOPE), "case=close-still-focusable");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=empty-focus-close"
    );
    harness.cx.simulate_keystrokes("escape");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseAppPicker)),
        "case=escape-closes"
    );
    assert!(
        !harness.rendered("chrome:app-picker-overlay"),
        "case=closed"
    );
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(TAB_ADD_SCOPE),
        "case=focus-restored"
    );
}

#[test]
fn empty_tab_shows_ws9_action_and_opens_existing_tab_picker() {
    let mut harness = Harness::new(empty_tab_fixture());
    assert!(harness.rendered(TAB_EMPTY_SELECTOR), "case=ws9-empty-state");
    assert!(
        harness.rendered(TAB_EMPTY_OPEN_SCOPE),
        "case=ws9-open-action"
    );
    harness.drain();
    harness.click(TAB_EMPTY_OPEN_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenAppPicker(
            AppPickerTarget::existing_tab("tab-1")
        ))],
        "case=one-open-existing-command"
    );
    assert!(
        harness.rendered("chrome:app-picker-overlay"),
        "case=picker-open"
    );
    let model_frame = harness
        .model
        .read_with(&harness.cx, |model, _| model.shell_frame());
    let AppPickerFrame::Open(dialog) = model_frame.app_picker() else {
        panic!("expected open picker");
    };
    assert_eq!(dialog.target().tab(), Some("tab-1"), "case=existing-target");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(entry_scope(SAMPLE).as_str()),
        "case=focus-first-entry"
    );
}

#[test]
fn picker_keyboard_focus_and_tab_containment() {
    let mut harness = Harness::new(ready_with_entries());
    open_from_tab_bar(&mut harness);
    harness.drain();
    let sample_scope = entry_scope(SAMPLE);
    let other_scope = entry_scope(OTHER_APP);
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(sample_scope.as_str()),
        "case=initial-focus"
    );
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(other_scope.as_str()),
        "case=tab-next-entry"
    );
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=tab-close"
    );
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(sample_scope.as_str()),
        "case=tab-wraps"
    );
    harness.cx.simulate_keystrokes("shift-tab");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=shift-tab-wraps"
    );
    harness.press("enter");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseAppPicker)),
        "case=close-chip-keyboard"
    );
    assert!(!harness.rendered("chrome:app-picker-overlay"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(TAB_ADD_SCOPE),
        "case=close-restores-focus"
    );
}

#[test]
fn picker_pending_disables_entries_and_cycles_only_close() {
    let mut harness = Harness::new(ready_with_entries());
    open_from_tab_bar(&mut harness);
    harness.drain();
    harness.press("enter");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::SubmitAppPickerEntry {
            app: SAMPLE.to_owned()
        })),
        "case=entry-keyboard-submit"
    );
    assert!(
        harness.rendered("chrome:app-picker-pending"),
        "case=pending"
    );
    assert!(
        harness.rendered("chrome:app-picker-pending-glyph"),
        "case=pending-glyph"
    );
    assert!(!harness.rendered("chrome:app-picker-error"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=pending-moves-focus-off-entry"
    );
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=pending-tab-cycle-only-close"
    );
    harness.click(SAMPLE_ENTRY_SELECTOR);
    assert!(
        harness.drain().is_empty(),
        "case=pending-entry-click-refused"
    );
}

#[test]
fn picker_error_keeps_open_and_created_closes() {
    let mut harness = Harness::new(ready_with_entries());
    open_from_tab_bar(&mut harness);
    harness.drain();
    harness.click(SAMPLE_ENTRY_SELECTOR);
    harness.drain();
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_app_picker_error(&worker(), "app.unknown_app");
    });
    harness.sync();
    assert!(harness.rendered("chrome:app-picker-error"), "case=error");
    assert!(
        harness.rendered("chrome:app-picker-error-glyph"),
        "case=error-glyph"
    );
    assert!(!harness.rendered("chrome:app-picker-pending"));
    assert!(
        harness.rendered(SAMPLE_ENTRY_SELECTOR),
        "case=error-keeps-picker-and-entries"
    );
    harness.click(SAMPLE_ENTRY_SELECTOR);
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::SubmitAppPickerEntry {
            app: SAMPLE.to_owned()
        })),
        "case=retry-after-error"
    );
    assert!(
        !harness.rendered("chrome:app-picker-error"),
        "case=resubmit-clears-error"
    );
    assert!(harness.rendered("chrome:app-picker-pending"));
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_app_picker_created(&worker(), Some("tab-1"));
    });
    harness.sync();
    assert!(
        !harness.rendered("chrome:app-picker-overlay"),
        "case=created-closes"
    );
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(TAB_ADD_SCOPE),
        "case=created-restores-focus"
    );
}

#[test]
fn picker_overlay_occludes_background_clicks() {
    let mut harness = Harness::new(ready_with_entries());
    open_from_tab_bar(&mut harness);
    harness.drain();
    harness.click(TAB_ADD_SCOPE);
    harness.click("worker:b1");
    assert!(
        harness.drain().is_empty(),
        "case=background-controls-blocked"
    );
    assert!(harness.rendered("chrome:app-picker-overlay"));
}

#[test]
fn picker_close_chip_and_resubmit_error_keep_host_inputs() {
    let mut harness = Harness::new(empty_tab_fixture());
    harness.click(TAB_EMPTY_OPEN_SCOPE);
    harness.drain();
    harness.click(SAMPLE_ENTRY_SELECTOR);
    harness.drain();
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_app_picker_error(&worker(), "app.offline");
    });
    harness.sync();
    assert!(
        harness.rendered("chrome:app-picker-error"),
        "case=host-reported-error-visible"
    );
    harness.click(CLOSE_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::CloseAppPicker)],
        "case=close-chip"
    );
    assert!(
        !harness.rendered("chrome:app-picker-overlay"),
        "case=closed-by-chip"
    );
    assert!(
        harness.rendered(TAB_EMPTY_OPEN_SCOPE),
        "case=ws9-action-still-focusable"
    );
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(TAB_EMPTY_OPEN_SCOPE),
        "case=return-focus-to-empty-action"
    );
}

#[test]
fn picker_arrow_navigation_and_enter_select_entry() {
    let mut harness = Harness::new(empty_tab_fixture());
    harness.click(TAB_EMPTY_OPEN_SCOPE);
    harness.drain();
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(entry_scope(SAMPLE).as_str()),
        "case=initial-first-entry"
    );
    harness.press("down");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(entry_scope(OTHER_APP).as_str()),
        "case=down-moves-to-second-entry"
    );
    harness.press("up");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(entry_scope(SAMPLE).as_str()),
        "case=up-moves-back-to-first-entry"
    );
    harness.press("down");
    harness.cx.run_until_parked();
    harness.press("enter");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitAppPickerEntry {
            app: OTHER_APP.to_owned(),
        })],
        "case=enter-submits-selected-entry"
    );
}
