//! Window-level tests of the project tree and create-project dialog
//! (`docs/specs/ui/07-projects.md`).

use gpui::ClipboardItem;

use lattice_deck_model::{ChromeInput, ShellInput};

use super::{Harness, chrome, ready};
use crate::fixtures::{
    FIXTURE_PROJECT, Fixture, IIDS, projects_node, session_of, tab_of, worker, workspace_of,
};
use crate::render::WORKSPACE_EMPTY_SESSION_SELECTOR;
use crate::render::project_create::{
    BOUNDS_REASON_SELECTOR, CLOSE_SCOPE, FOLDER_SCOPE, NAME_SCOPE, SUBMIT_SCOPE,
};
use crate::render::projects::{PROJECT_EMPTY_OPEN_SCOPE, PROJECT_OPEN_SCOPE};

const OTHER_PROJECT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ADD_SESSION: &str = "project-add-session:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const PENDING_ROW: &str = "session-create-pending:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const ERROR_ROW: &str = "session-create-error:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const FIXTURE_PROJECT_SELECTOR: &str = "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const OTHER_PROJECT_SELECTOR: &str = "project:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn open_project_dialog(harness: &mut Harness) {
    harness.click(PROJECT_OPEN_SCOPE);
}

fn filled_project_dialog() -> Harness {
    let mut harness = Harness::new(ready());
    open_project_dialog(&mut harness);
    harness.click("chrome:project-create-name");
    harness.cx.simulate_input("Apollo");
    harness.click("chrome:project-create-folder");
    harness.cx.simulate_input("/work/apollo");
    harness
}

fn submitted_fields(inputs: &[ShellInput]) -> Vec<(String, String)> {
    inputs
        .iter()
        .filter_map(|input| match input {
            ShellInput::Chrome(ChromeInput::SubmitProjectCreate(fields)) => {
                Some((fields.name().to_owned(), fields.folder().to_owned()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn project_tree_renders_known_rows_and_nested_sessions() {
    let mut fixture = ready();
    fixture.projects(&[
        (FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0),
        (OTHER_PROJECT, "Beta", "/work/beta", 2.0),
    ]);
    let mut harness = Harness::new(fixture);
    assert!(harness.rendered(PROJECT_OPEN_SCOPE), "case=header-action");
    assert!(
        harness.rendered(FIXTURE_PROJECT_SELECTOR),
        "case=known-project-row"
    );
    assert!(
        harness.rendered(OTHER_PROJECT_SELECTOR),
        "case=second-project-row"
    );
    assert!(harness.rendered("session:session-1"), "case=session-row");
    assert!(!harness.rendered("chrome:projects-empty"), "case=not-empty");
    assert!(
        harness.rendered("workerpanel:w-action"),
        "case=extension-fragment-beside-tree"
    );
}

#[test]
fn unconfirmed_projects_hide_rows_and_never_flash_the_empty_state() {
    let mut harness = Harness::new(ready());
    assert!(harness.rendered(PROJECT_OPEN_SCOPE), "case=header-action");
    assert!(!harness.rendered("chrome:projects-empty"));
    assert!(
        !harness.rendered(FIXTURE_PROJECT_SELECTOR),
        "case=unconfirmed-no-row"
    );
    assert!(
        !harness.rendered("session:session-1"),
        "case=unconfirmed-no-session-row"
    );
}

#[test]
fn confirmed_empty_replica_shows_the_ps7_empty_state_with_recovery_action() {
    let mut harness = Harness::new(Fixture::confirmed_empty());
    assert!(
        harness.rendered("chrome:projects-empty"),
        "case=empty-state"
    );
    assert!(
        harness.rendered(PROJECT_EMPTY_OPEN_SCOPE),
        "case=empty-recovery-action"
    );
    harness.click(PROJECT_EMPTY_OPEN_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenProjectCreate)],
        "case=one-open-command"
    );
    assert!(harness.rendered("chrome:project-create-name"));
}

#[test]
fn plus_project_header_action_emits_open_project_create() {
    let mut harness = Harness::new(ready());
    harness.click(PROJECT_OPEN_SCOPE);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::OpenProjectCreate)],
        "case=header-open"
    );
    assert!(harness.rendered("chrome:project-create-name"));
    assert!(harness.rendered("chrome:project-create-folder"));
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));
}

#[test]
fn synthetic_row_is_rendered_with_its_opaque_id() {
    let mut fixture = ready();
    fixture.projects(&[(OTHER_PROJECT, "Beta", "/work/beta", 2.0)]);
    let mut harness = Harness::new(fixture);
    assert!(harness.rendered(OTHER_PROJECT_SELECTOR), "case=known-row");
    assert!(
        harness.rendered(FIXTURE_PROJECT_SELECTOR),
        "case=synthetic-row"
    );
    assert!(harness.rendered("session:session-1"), "case=nested-session");
}

#[test]
fn create_project_dialog_has_exactly_two_fields_and_can_open_close() {
    let mut harness = Harness::new(ready());
    open_project_dialog(&mut harness);
    harness.drain();
    assert!(harness.rendered("chrome:project-create-name"));
    assert!(harness.rendered("chrome:project-create-folder"));
    assert!(harness.rendered("chrome:project-create-submit"));
    assert!(harness.rendered("chrome:project-create-close"));
    assert!(!harness.rendered("chrome:project-create-pending"));
    assert!(!harness.rendered("chrome:project-create-error"));
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));

    harness.cx.simulate_keystrokes("escape");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseProjectCreate))
    );
    assert!(!harness.rendered("chrome:project-create-name"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(PROJECT_OPEN_SCOPE),
        "case=return-focus"
    );

    open_project_dialog(&mut harness);
    harness.drain();
    harness.click("chrome:project-create-close");
    assert_eq!(
        harness.drain().last(),
        Some(&chrome(ChromeInput::CloseProjectCreate))
    );
    assert!(!harness.rendered("chrome:project-create-name"));
}

#[test]
fn typing_fields_and_pressing_enter_submits_both_fields() {
    let mut harness = filled_project_dialog();
    harness.drain();
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        submitted_fields(&harness.drain()),
        [("Apollo".to_owned(), "/work/apollo".to_owned())],
        "case=fields"
    );
}

#[test]
fn create_button_submits_current_drafts() {
    let mut harness = filled_project_dialog();
    harness.drain();
    harness.click("chrome:project-create-submit");
    let inputs = harness.drain();
    assert_eq!(
        submitted_fields(&inputs),
        [("Apollo".to_owned(), "/work/apollo".to_owned())],
        "case=button"
    );
    assert!(inputs.iter().any(|input| matches!(
        input,
        ShellInput::Chrome(ChromeInput::SubmitProjectCreate(_))
    )));
}

#[test]
fn pending_dialog_waits_disables_submit_and_moves_focus() {
    let mut harness = filled_project_dialog();
    harness.drain();
    assert_eq!(harness.focused_scope().as_deref(), Some(FOLDER_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(SUBMIT_SCOPE));
    harness.press("enter");
    assert!(harness.rendered("chrome:project-create-pending"));
    assert!(harness.rendered("chrome:project-create-pending-glyph"));
    assert!(!harness.rendered("chrome:project-create-error"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(NAME_SCOPE),
        "case=submit-focus-moves-out"
    );
    let first = submitted_fields(&harness.drain());
    assert_eq!(first.len(), 1);
    harness.cx.simulate_keystrokes("enter");
    assert!(
        submitted_fields(&harness.drain()).is_empty(),
        "case=duplicate-submit-by-enter-refused"
    );
    // Pending removes submit from the modal tab cycle.
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(FOLDER_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(CLOSE_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));
    harness.click("chrome:project-create-submit");
    assert!(
        submitted_fields(&harness.drain()).is_empty(),
        "case=disabled-submit-click-refused"
    );
}

#[test]
fn inline_error_keeps_dialog_open_and_drafts() {
    let mut harness = filled_project_dialog();
    harness.drain();
    harness.cx.simulate_keystrokes("enter");
    harness.drain();
    harness.model.update(&mut harness.cx, |model, _| {
        model.report_project_create_error(&worker(), "project.duplicate_name");
    });
    harness.sync();
    assert!(harness.rendered("chrome:project-create-name"));
    assert!(harness.rendered("chrome:project-create-error"));
    assert!(harness.rendered("chrome:project-create-error-glyph"));
    assert!(!harness.rendered("chrome:project-create-pending"));
    assert!(!harness.rendered("chrome:project-create-pending-glyph"));
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        submitted_fields(&harness.drain()),
        [("Apollo".to_owned(), "/work/apollo".to_owned())],
        "case=draft-kept-on-error"
    );
}

#[test]
fn modal_tab_cycles_only_dialog_controls_and_escape_closes() {
    let mut harness = Harness::new(ready());
    open_project_dialog(&mut harness);
    harness.drain();
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(FOLDER_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(SUBMIT_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(CLOSE_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));
    harness.cx.simulate_keystrokes("shift-tab");
    assert_eq!(harness.focused_scope().as_deref(), Some(CLOSE_SCOPE));
    harness.cx.simulate_keystrokes("escape");
    assert!(!harness.rendered("chrome:project-create-name"));
    assert_eq!(harness.focused_scope().as_deref(), Some(PROJECT_OPEN_SCOPE));
}

#[test]
fn create_dialog_overlay_occludes_background_clicks() {
    let mut harness = Harness::new(ready());
    open_project_dialog(&mut harness);
    assert_eq!(harness.drain(), [chrome(ChromeInput::OpenProjectCreate)]);
    harness.click(PROJECT_OPEN_SCOPE);
    harness.click("worker:b1");
    assert!(
        harness.drain().is_empty(),
        "background controls cannot activate through the overlay"
    );
}

#[test]
fn paste_chord_appends_clipboard_text_to_the_focused_field() {
    let mut harness = Harness::new(ready());
    harness
        .cx
        .write_to_clipboard(ClipboardItem::new_string("/work/pasted".to_owned()));
    open_project_dialog(&mut harness);
    harness.drain();
    harness.click("chrome:project-create-name");
    harness.cx.simulate_input("Apollo");
    harness.click("chrome:project-create-folder");
    harness.cx.simulate_keystrokes("ctrl-v");
    harness.cx.simulate_keystrokes("enter");
    assert_eq!(
        submitted_fields(&harness.drain()),
        [("Apollo".to_owned(), "/work/pasted".to_owned())],
        "case=paste-chord"
    );
}

#[test]
fn zero_worker_shell_has_no_plus_project_action() {
    let fixture = Fixture {
        model: lattice_deck_model::DeckModel::default(),
    };
    let mut harness = Harness::new(fixture);
    assert!(!harness.rendered(PROJECT_OPEN_SCOPE));
    assert!(!harness.rendered("chrome:projects-empty"));
}

#[test]
fn success_from_empty_state_restores_focus_to_header_action() {
    let mut harness = Harness::new(Fixture::confirmed_empty());
    harness.click(PROJECT_EMPTY_OPEN_SCOPE);
    harness.click("chrome:project-create-name");
    harness.cx.simulate_input("Apollo");
    harness.click("chrome:project-create-folder");
    harness.cx.simulate_input("/work/apollo");
    harness.click("chrome:project-create-submit");
    assert!(harness.rendered("chrome:project-create-pending"));
    harness.model.update(&mut harness.cx, |model, _| {
        let worker_id = worker();
        model
            .ingest_projects(
                &worker_id,
                &projects_node(&[(FIXTURE_PROJECT, "Apollo", "/work/apollo", 1.0)]),
            )
            .expect("valid projects");
        model.report_project_create_succeeded(&worker_id);
    });
    harness.sync();
    assert!(!harness.rendered("chrome:projects-empty"));
    assert!(harness.rendered(FIXTURE_PROJECT_SELECTOR));
    assert!(!harness.rendered("chrome:project-create-name"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(PROJECT_OPEN_SCOPE),
        "case=removed-empty-action-falls-back-to-header"
    );
}

#[test]
fn closing_from_empty_state_restores_its_recovery_action() {
    let mut harness = Harness::new(Fixture::confirmed_empty());
    harness.click(PROJECT_EMPTY_OPEN_SCOPE);
    harness.drain();
    harness.cx.simulate_keystrokes("escape");
    assert!(!harness.rendered("chrome:project-create-name"));
    assert!(harness.rendered("chrome:projects-empty"));
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(PROJECT_EMPTY_OPEN_SCOPE),
        "case=empty-action-still-rendered"
    );
}

#[test]
fn over_bound_draft_shows_local_failure_and_blocks_submit() {
    let mut harness = Harness::new(ready());
    harness
        .cx
        .write_to_clipboard(ClipboardItem::new_string("n".repeat(257)));
    open_project_dialog(&mut harness);
    harness.drain();
    harness.cx.simulate_keystrokes("ctrl-v");
    harness.click("chrome:project-create-folder");
    harness.cx.simulate_input("/work/apollo");
    assert!(harness.rendered("chrome:project-create-error"));
    assert!(harness.rendered("chrome:project-create-error-glyph"));
    assert!(harness.rendered(BOUNDS_REASON_SELECTOR));
    assert!(!harness.rendered("chrome:project-create-pending"));
    harness.cx.simulate_keystrokes("enter");
    harness.click("chrome:project-create-submit");
    assert!(harness.drain().is_empty(), "case=over-bound-emits-nothing");
    assert!(harness.rendered("chrome:project-create-name"));
}

#[test]
fn keyboard_enter_and_space_activate_close_and_submit() {
    for key in ["enter", "space"] {
        let mut harness = Harness::new(ready());
        open_project_dialog(&mut harness);
        harness.drain();
        harness.cx.simulate_keystrokes("shift-tab");
        assert_eq!(
            harness.focused_scope().as_deref(),
            Some(CLOSE_SCOPE),
            "case=for-key:{key}"
        );
        harness.press(key);
        assert_eq!(
            harness.drain().last(),
            Some(&chrome(ChromeInput::CloseProjectCreate)),
            "case=close-for-key:{key}"
        );
        assert!(!harness.rendered("chrome:project-create-name"));
    }
    for key in ["enter", "space"] {
        let mut harness = filled_project_dialog();
        harness.drain();
        harness.cx.simulate_keystrokes("tab");
        assert_eq!(
            harness.focused_scope().as_deref(),
            Some(SUBMIT_SCOPE),
            "case=submit-focus-for-key:{key}"
        );
        harness.press(key);
        assert_eq!(
            submitted_fields(&harness.drain()),
            [("Apollo".to_owned(), "/work/apollo".to_owned())],
            "case=submit-for-key:{key}"
        );
    }
}

fn fixture_with_project() -> Fixture {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    fixture
}

fn focus_scope_by_tab(harness: &mut Harness, scope: &str) {
    for _ in 0..64 {
        if harness.focused_scope().as_deref() == Some(scope) {
            return;
        }
        harness.cx.simulate_keystrokes("tab");
        harness.cx.run_until_parked();
    }
    panic!("case=focus-reachable:{scope}");
}

fn multi_session_fixture() -> Fixture {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    fixture.ingest_workspace(&workspace_of(vec![
        session_of(
            "session-1",
            FIXTURE_PROJECT,
            "First",
            vec![tab_of("tab-1", "One", &[("placement-0", IIDS[0])])],
        ),
        session_of(
            "session-2",
            FIXTURE_PROJECT,
            "Second",
            vec![tab_of("tab-2", "Two", &[("placement-1", IIDS[0])])],
        ),
    ]));
    fixture
}

fn multi_tab_fixture() -> Fixture {
    let mut fixture = ready();
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![
            tab_of("tab-1", "One", &[("placement-0", IIDS[0])]),
            tab_of("tab-2", "Two", &[("placement-1", IIDS[0])]),
        ],
    )]));
    fixture
}

#[test]
fn plus_session_renders_only_under_known_project_rows() {
    let mut fixture = ready();
    fixture.projects(&[(OTHER_PROJECT, "Beta", "/work/beta", 2.0)]);
    let mut harness = Harness::new(fixture);
    assert!(
        harness.rendered("project-add-session:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
        "case=known-project-has-entry"
    );
    assert!(
        !harness.rendered(ADD_SESSION),
        "case=synthetic-row-has-no-entry"
    );
}

#[test]
fn clicking_plus_session_emits_bound_submit_and_shows_inline_states() {
    let mut harness = Harness::new(fixture_with_project());
    harness.drain();
    harness.click(ADD_SESSION);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitSessionCreate {
            worker: worker(),
            project: FIXTURE_PROJECT.to_owned(),
        })],
        "case=bound-create-command"
    );
    assert!(harness.rendered(PENDING_ROW), "case=pending-row");
    assert!(
        harness.rendered("session-create-pending-glyph:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a"),
        "case=pending-glyph"
    );
    assert!(!harness.rendered(ERROR_ROW), "case=no-error-while-pending");
    assert!(
        !harness.rendered("session:session-2"),
        "case=no-optimistic-row"
    );

    harness.click(ADD_SESSION);
    assert!(
        harness.drain().is_empty(),
        "case=pending-entry-emits-nothing"
    );

    harness.model.update(&mut harness.cx, |model, _| {
        model.report_session_create_error(&worker(), FIXTURE_PROJECT, "session.bounds_exceeded");
    });
    harness.sync();
    assert!(harness.rendered(ERROR_ROW), "case=error-row");
    assert!(!harness.rendered(PENDING_ROW), "case=pending-cleared");
    assert!(
        harness.rendered("session-create-error-glyph:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a"),
        "case=error-glyph"
    );

    harness.click(ADD_SESSION);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitSessionCreate {
            worker: worker(),
            project: FIXTURE_PROJECT.to_owned(),
        })],
        "case=resubmit-after-error"
    );
    assert!(harness.rendered(PENDING_ROW), "case=resubmit-pending");
    assert!(!harness.rendered(ERROR_ROW), "case=resubmit-clears-error");
}

#[test]
fn session_create_offline_click_shows_offline_error_inline() {
    let mut fixture = fixture_with_project();
    fixture.link(lattice_deck_model::LinkState::Offline { code: "down" });
    let mut harness = Harness::new(fixture);
    harness.click(ADD_SESSION);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitSessionCreate {
            worker: worker(),
            project: FIXTURE_PROJECT.to_owned(),
        })],
        "case=emits-create-command"
    );
    assert!(harness.rendered(ERROR_ROW), "case=offline-error-row");
    assert!(!harness.rendered(PENDING_ROW), "case=no-pending");
}

#[test]
fn keyboard_enter_and_space_activate_plus_session() {
    for key in ["enter", "space"] {
        let mut harness = Harness::new(fixture_with_project());
        harness.drain();
        let scope = format!("chrome:project-add-session:{FIXTURE_PROJECT}");
        focus_scope_by_tab(&mut harness, &scope);
        harness.press(key);
        assert_eq!(
            harness.drain(),
            [chrome(ChromeInput::SubmitSessionCreate {
                worker: worker(),
                project: FIXTURE_PROJECT.to_owned(),
            })],
            "case=key:{key}"
        );
        assert!(harness.rendered(PENDING_ROW), "case=key:{key}:pending");
    }
}

#[test]
fn session_rows_show_selected_treatment_and_clicking_selects_the_session() {
    let mut harness = Harness::new(multi_session_fixture());
    assert!(
        harness.rendered("session-selected:session-1"),
        "case=first-selected"
    );
    assert!(
        !harness.rendered("session-selected:session-2"),
        "case=second-not-selected"
    );
    assert!(
        harness.rendered("tab-active:tab-1"),
        "case=first-tab-active"
    );
    assert!(
        harness.rendered("pane:placement-0"),
        "case=first-pane-rendered"
    );
    assert!(
        !harness.rendered("pane:placement-1"),
        "case=unselected-session-pane-hidden"
    );

    harness.click("session:session-2");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SelectSession {
            worker: worker(),
            session_id: "session-2".to_owned(),
        })],
        "case=select-session-command"
    );
    assert!(
        harness.rendered("session-selected:session-2"),
        "case=second-selected"
    );
    assert!(
        !harness.rendered("session-selected:session-1"),
        "case=first-deselected"
    );
    assert!(
        harness.rendered("tab-active:tab-2"),
        "case=second-tab-active"
    );
    assert!(
        harness.rendered("pane:placement-1"),
        "case=second-pane-shown"
    );
    assert!(
        !harness.rendered("pane:placement-0"),
        "case=first-pane-hidden"
    );
}

#[test]
fn workspace_shows_only_selected_session_active_tab_and_tab_clicks_select() {
    let mut harness = Harness::new(multi_tab_fixture());
    assert!(harness.rendered("tab:tab-1"), "case=tab-row-1");
    assert!(harness.rendered("tab:tab-2"), "case=tab-row-2");
    assert!(harness.rendered("tab-active:tab-1"), "case=tab-1-active");
    assert!(!harness.rendered("tab-active:tab-2"), "case=tab-2-inactive");
    assert!(harness.rendered("pane:placement-0"), "case=tab-1-pane");
    assert!(!harness.rendered("pane:placement-1"), "case=tab-2-hidden");

    harness.click("tab:tab-2");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SelectTab {
            worker: worker(),
            tab_id: "tab-2".to_owned(),
        })],
        "case=select-tab-command"
    );
    assert!(harness.rendered("tab-active:tab-2"), "case=tab-2-active");
    assert!(!harness.rendered("tab-active:tab-1"), "case=tab-1-inactive");
    assert!(harness.rendered("pane:placement-1"), "case=tab-2-pane");
    assert!(!harness.rendered("pane:placement-0"), "case=tab-1-hidden");
}

#[test]
fn keyboard_activates_session_and_tab_rows() {
    let mut harness = Harness::new(multi_session_fixture());
    harness.drain();
    focus_scope_by_tab(&mut harness, "chrome:session:session-2");
    harness.press("enter");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SelectSession {
            worker: worker(),
            session_id: "session-2".to_owned(),
        })],
        "case=keyboard-session"
    );
    focus_scope_by_tab(&mut harness, "chrome:tab:tab-2");
    harness.press("space");
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SelectTab {
            worker: worker(),
            tab_id: "tab-2".to_owned(),
        })],
        "case=keyboard-tab"
    );
}

#[test]
fn over_bound_drafts_skip_submit_in_modal_tab_cycle() {
    let mut harness = Harness::new(ready());
    harness
        .cx
        .write_to_clipboard(ClipboardItem::new_string("n".repeat(257)));
    open_project_dialog(&mut harness);
    harness.drain();
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));
    harness.cx.simulate_keystrokes("ctrl-v");
    harness.cx.run_until_parked();
    assert!(harness.rendered("chrome:project-create-error"));
    harness.cx.simulate_keystrokes("tab");
    harness.cx.run_until_parked();
    assert_eq!(harness.focused_scope().as_deref(), Some(FOLDER_SCOPE));
    harness.cx.simulate_keystrokes("tab");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=forward-skips-submit"
    );
    harness.cx.simulate_keystrokes("tab");
    harness.cx.run_until_parked();
    assert_eq!(harness.focused_scope().as_deref(), Some(NAME_SCOPE));
    harness.cx.simulate_keystrokes("shift-tab");
    harness.cx.run_until_parked();
    assert_eq!(
        harness.focused_scope().as_deref(),
        Some(CLOSE_SCOPE),
        "case=backward-skips-submit"
    );
}

#[test]
fn created_zero_tab_session_shows_workspace_empty_placeholder() {
    let mut harness = Harness::new(fixture_with_project());
    harness.drain();
    harness.click(ADD_SESSION);
    assert_eq!(
        harness.drain(),
        [chrome(ChromeInput::SubmitSessionCreate {
            worker: worker(),
            project: FIXTURE_PROJECT.to_owned(),
        })],
        "case=created-command"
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
    assert!(harness.rendered("session:s-new"), "case=session-row");
    assert!(
        harness.rendered("session-selected:s-new"),
        "case=new-session-selected"
    );
    assert!(
        harness.rendered(WORKSPACE_EMPTY_SESSION_SELECTOR),
        "case=empty-session-placeholder"
    );
    assert!(
        !harness.rendered("chrome:tab-bar"),
        "case=dead-tab-bar-hidden"
    );
    assert!(!harness.rendered(PENDING_ROW), "case=create-settled");
}
