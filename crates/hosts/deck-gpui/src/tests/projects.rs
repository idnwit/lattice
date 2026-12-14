//! Window-level tests of the project tree and create-project dialog
//! (`docs/specs/ui/07-projects.md`).

use gpui::ClipboardItem;

use lattice_deck_model::{ChromeInput, ShellInput};

use super::{Harness, chrome, ready};
use crate::fixtures::{FIXTURE_PROJECT, Fixture, projects_node, worker};
use crate::render::project_create::{
    BOUNDS_REASON_SELECTOR, CLOSE_SCOPE, FOLDER_SCOPE, NAME_SCOPE, SUBMIT_SCOPE,
};
use crate::render::projects::{PROJECT_EMPTY_OPEN_SCOPE, PROJECT_OPEN_SCOPE};

const OTHER_PROJECT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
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
