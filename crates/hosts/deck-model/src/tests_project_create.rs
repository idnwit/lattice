//! Create-project dialog and shell-frame tree projection tests (PS-1..PS-12,
//! PS-19, PS-20..PS-29).

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{PRJ_MAX_FOLDER_BYTES, PRJ_MAX_NAME_BYTES, ProjectError};

use crate::{
    ChromeInput, DeckInputError, DeckModel, InputRoute, LinkPath, LinkState, ProjectCreateFields,
    ProjectCreateFrame, ProjectTreeRow, ShellInput, WorkerConfig, WorkerId,
};

const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

fn project(name: &str, folder: &str, created: f64) -> Node {
    object(
        "project",
        &[
            ("name", Node::string(name)),
            ("folder", Node::string(folder)),
            ("created", Node::number(created).expect("finite")),
        ],
    )
}

fn projects(records: &[(&str, Node)]) -> Node {
    Node::Map(
        records
            .iter()
            .map(|(id, record)| ((*id).to_owned(), record.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn session(id: &str, project: &str, title: &str) -> Node {
    object(
        "session",
        &[
            ("id", Node::string(id)),
            ("project", Node::string(project)),
            ("title", Node::string(title)),
            ("tabs", Node::List(Vec::new())),
        ],
    )
}

fn workspace(sessions: Vec<Node>) -> Node {
    object("workspace", &[("sessions", Node::List(sessions))])
}

fn worker(id: &str) -> WorkerId {
    WorkerId::new(id).expect("valid worker id")
}

fn direct() -> LinkState {
    LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 5,
    }
}

fn model_with(id: &WorkerId, title: &str) -> DeckModel {
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(id.clone(), title, direct()));
    model
}

fn dialog(model: &DeckModel) -> crate::ProjectCreateDialogFrame {
    match model.shell_frame().project_create() {
        ProjectCreateFrame::Dialog(dialog) => dialog.clone(),
        other => panic!("expected project dialog, got {other:?}"),
    }
}

fn fields(name: &str, folder: &str) -> ProjectCreateFields {
    ProjectCreateFields::try_new(name, folder).expect("fields within bounds")
}

fn chrome(input: ChromeInput) -> ShellInput {
    ShellInput::Chrome(input)
}

fn open(model: &mut DeckModel) {
    model
        .route_input(chrome(ChromeInput::OpenProjectCreate))
        .expect("open routes with an active worker");
}

fn submit(model: &mut DeckModel, name: &str, folder: &str) -> crate::ProjectCreateFields {
    let fields = fields(name, folder);
    let input = ChromeInput::SubmitProjectCreate(fields.clone());
    let routed = model
        .route_input(chrome(input.clone()))
        .expect("submit routes while dialog is open");
    assert_eq!(routed, InputRoute::Chrome(input));
    fields
}

#[test]
fn shell_frame_exposes_active_worker_tree_and_confirmation_signal() {
    let worker_a = worker("worker-a");
    let worker_b = worker("worker-b");
    let mut model = model_with(&worker_a, "build-01");
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "build-02", direct()));

    let before = model.shell_frame();
    assert!(!before.projects_confirmed(), "case=not-confirmed");
    assert!(before.projects().is_empty(), "case=no-rows-before-confirm");

    model
        .ingest_projects(
            &worker_a,
            &projects(&[
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
            ]),
        )
        .expect("valid projects");
    model
        .ingest_workspace(
            &worker_a,
            &workspace(vec![
                session("s-first", PROJECT_A, "First"),
                session("s-second", PROJECT_A, "Second"),
            ]),
        )
        .expect("valid workspace");

    let frame = model.shell_frame();
    assert!(frame.projects_confirmed(), "case=confirmed");
    let rows = frame.projects().rows();
    assert_eq!(rows.len(), 2, "case=row-count");
    assert_eq!(rows[0].id(), PROJECT_A, "case=created-order-first");
    assert_eq!(rows[1].id(), PROJECT_B, "case=created-order-second");
    let ProjectTreeRow::Known(alpha) = &rows[0] else {
        panic!("expected known Alpha row");
    };
    assert_eq!(alpha.name(), "Alpha", "case=name");
    assert_eq!(alpha.folder(), "/work/alpha", "case=folder");
    let sessions: Vec<(&str, &str)> = alpha
        .sessions()
        .iter()
        .map(|row| (row.id(), row.title()))
        .collect();
    assert_eq!(
        sessions,
        [("s-first", "First"), ("s-second", "Second")],
        "case=session-order-and-titles"
    );
    let ProjectTreeRow::Known(beta) = &rows[1] else {
        panic!("expected known Beta row");
    };
    assert_eq!(beta.name(), "Beta", "case=second-name");
    assert!(beta.sessions().is_empty(), "case=zero-sessions");

    // Switching workers switches the exposed tree wholesale (FR-5).
    model.select_worker(&worker_b).expect("worker b selects");
    let other = model.shell_frame();
    assert!(
        !other.projects_confirmed(),
        "case=other-worker-not-confirmed"
    );
    assert!(other.projects().is_empty(), "case=other-worker-has-no-rows");
}

#[test]
fn shell_frame_distinguishes_unconfirmed_from_confirmed_empty() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    let unconfirmed = model.shell_frame();
    assert!(!unconfirmed.projects_confirmed());
    assert!(unconfirmed.projects().is_empty());

    model
        .ingest_projects(&worker, &projects(&[]))
        .expect("empty projects");
    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("empty workspace");
    let confirmed = model.shell_frame();
    assert!(confirmed.projects_confirmed(), "case=confirmed-empty");
    assert!(confirmed.projects().is_empty(), "case=no-rows");
}

#[test]
fn shell_frame_exposes_synthetic_rows_after_known_projects() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    model
        .ingest_projects(
            &worker,
            &projects(&[(PROJECT_A, project("Alpha", "/work/alpha", 1.0))]),
        )
        .expect("valid projects");
    let unknown = "dddddddddddddddddddddddddddddddd";
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![session("sorphan", unknown, "Orphan")]),
        )
        .expect("valid workspace");

    let frame = model.shell_frame();
    let rows = frame.projects().rows();
    assert_eq!(rows.len(), 2, "case=known-plus-synthetic");
    assert!(!rows[0].is_unknown(), "case=known-first");
    assert!(rows[1].is_unknown(), "case=synthetic-after-known");
    assert_eq!(rows[1].id(), unknown, "case=opaque-id");
    assert_eq!(rows[1].sessions()[0].title(), "Orphan", "case=title");
}

#[test]
fn open_project_create_requires_an_active_worker() {
    let mut model = DeckModel::default();
    let error = model
        .route_input(chrome(ChromeInput::OpenProjectCreate))
        .expect_err("no active worker names no dialog target");
    assert_eq!(error, DeckInputError::UnknownChromeTarget);
    assert_eq!(
        model.shell_frame().project_create(),
        &ProjectCreateFrame::Closed
    );
}

#[test]
fn open_project_create_names_the_active_worker_and_stays_bound() {
    let worker_a = worker("worker-a");
    let worker_b = worker("worker-b");
    let mut model = model_with(&worker_a, "build-01");
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "build-02", direct()));
    open(&mut model);
    let opened = dialog(&model);
    assert_eq!(opened.worker(), &worker_a, "case=worker-id");
    assert_eq!(opened.worker_title(), "build-01", "case=worker-title");
    assert_eq!(opened.error(), None, "case=no-error");
    assert!(!opened.pending(), "case=idle");

    model.select_worker(&worker_b).expect("worker b selects");
    let after = dialog(&model);
    assert_eq!(after.worker(), &worker_a, "case=stays-bound-id");
    assert_eq!(after.worker_title(), "build-01", "case=stays-bound-title");
}

#[test]
fn close_project_create_is_device_local_and_leaves_shared_state_untouched() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    model
        .ingest_projects(
            &worker,
            &projects(&[(PROJECT_A, project("Alpha", "/work/alpha", 1.0))]),
        )
        .expect("valid projects");
    open(&mut model);
    let before = model.shell_frame();
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    let after = model.shell_frame();
    assert_eq!(after.project_create(), &ProjectCreateFrame::Closed);
    assert_eq!(after.projects(), before.projects(), "case=tree-kept");
    assert_eq!(after.workers(), before.workers(), "case=workers-kept");
    assert_eq!(after.workspace(), before.workspace(), "case=workspace-kept");
    assert_eq!(
        after.worker_panel(),
        before.worker_panel(),
        "case=fragments-kept"
    );
}

#[test]
fn submit_marks_pending_without_optimistic_mutation() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    model
        .ingest_projects(&worker, &projects(&[]))
        .expect("valid projects");
    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("valid workspace");
    open(&mut model);
    let before = model.shell_frame();
    let fields = submit(&mut model, "Apollo", "/work/apollo");
    let after = model.shell_frame();
    let pending = dialog(&model);
    assert!(pending.pending(), "case=pending");
    assert_eq!(pending.error(), None, "case=error-cleared");
    assert!(
        after.projects().is_empty(),
        "case=no-optimistic-project-row"
    );
    assert_eq!(after.projects(), before.projects(), "case=tree-unchanged");
    assert!(after.projects_confirmed(), "case=confirmation-unchanged");
    assert_eq!(fields.name(), "Apollo");
    assert_eq!(fields.folder(), "/work/apollo");
}

#[test]
fn duplicate_submit_while_pending_is_refused() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    open(&mut model);
    submit(&mut model, "first", "/work/first");
    let before = model.shell_frame();
    let error = model
        .route_input(chrome(ChromeInput::SubmitProjectCreate(fields(
            "second",
            "/work/second",
        ))))
        .expect_err("duplicate submit is refused");
    assert_eq!(error, DeckInputError::Busy, "case=busy");
    assert_eq!(model.shell_frame(), before, "case=unchanged");
    assert!(dialog(&model).pending(), "case=still-pending");
}

#[test]
fn submit_requires_the_open_dialog() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    let error = model
        .route_input(chrome(ChromeInput::SubmitProjectCreate(fields(
            "name",
            "/work/name",
        ))))
        .expect_err("closed dialog refuses submit");
    assert_eq!(error, DeckInputError::UnknownChromeTarget);
    open(&mut model);
    submit(&mut model, "name", "/work/name");
    model.report_project_create_succeeded(&worker);
    let error = model
        .route_input(chrome(ChromeInput::SubmitProjectCreate(fields(
            "again",
            "/work/again",
        ))))
        .expect_err("success closes the dialog");
    assert_eq!(error, DeckInputError::UnknownChromeTarget);
}

#[test]
fn error_report_clears_pending_and_reopen_resets_error() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    open(&mut model);
    submit(&mut model, "first", "/work/first");
    model.report_project_create_error(&worker, "project.duplicate_name");
    let errored = dialog(&model);
    assert_eq!(
        errored.error(),
        Some("project.duplicate_name"),
        "case=error-code"
    );
    assert!(!errored.pending(), "case=pending-cleared");

    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    open(&mut model);
    let reopened = dialog(&model);
    assert_eq!(reopened.error(), None, "case=reopen-clears-error");
    assert!(!reopened.pending(), "case=reopen-idle");

    submit(&mut model, "second", "/work/second");
    let retried = dialog(&model);
    assert_eq!(retried.error(), None, "case=resubmit-clears-error");
    assert!(retried.pending(), "case=resubmit-pending");
}

#[test]
fn reopen_preserves_in_flight_submission_and_refuses_duplicates() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    open(&mut model);
    submit(&mut model, "first", "/work/first");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    open(&mut model);
    let reopened = dialog(&model);
    assert!(reopened.pending(), "case=pending-kept");
    assert_eq!(reopened.error(), None, "case=error-none");
    let error = model
        .route_input(chrome(ChromeInput::SubmitProjectCreate(fields(
            "second",
            "/work/second",
        ))))
        .expect_err("duplicate refused after reopen");
    assert_eq!(error, DeckInputError::Busy);
}

#[test]
fn late_error_while_closed_is_dropped_then_reopens_idle() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    open(&mut model);
    submit(&mut model, "first", "/work/first");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    model.report_project_create_error(&worker, "project.invalid_folder");
    assert_eq!(
        model.shell_frame().project_create(),
        &ProjectCreateFrame::Closed
    );
    open(&mut model);
    let reopened = dialog(&model);
    assert_eq!(reopened.error(), None, "case=closed-error-dropped");
    assert!(!reopened.pending(), "case=pending-cleared");
}

#[test]
fn succeeded_report_closes_dialog_and_clears_pending() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    open(&mut model);
    submit(&mut model, "Apollo", "/work/apollo");
    model.report_project_create_succeeded(&worker);
    assert_eq!(
        model.shell_frame().project_create(),
        &ProjectCreateFrame::Closed,
        "case=closed"
    );
    assert!(
        model.shell_frame().projects().is_empty(),
        "case=no-row-until-replica"
    );
    open(&mut model);
    let reopened = dialog(&model);
    assert!(!reopened.pending(), "case=pending-cleared");
    assert_eq!(reopened.error(), None, "case=idle");
}

#[test]
fn success_while_closed_clears_pending_and_reopens_idle() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker, "build-01");
    open(&mut model);
    submit(&mut model, "Apollo", "/work/apollo");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    model.report_project_create_succeeded(&worker);
    assert_eq!(
        model.shell_frame().project_create(),
        &ProjectCreateFrame::Closed,
        "case=stays-closed"
    );
    open(&mut model);
    let reopened = dialog(&model);
    assert!(!reopened.pending(), "case=pending-cleared");
    assert_eq!(reopened.error(), None, "case=idle");
}

#[test]
fn close_switch_worker_reopen_shows_own_idle_state() {
    let worker_a = worker("worker-a");
    let worker_b = worker("worker-b");
    let mut model = model_with(&worker_a, "build-01");
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "build-02", direct()));
    open(&mut model);
    submit(&mut model, "Apollo", "/work/apollo");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    model.select_worker(&worker_b).expect("worker b selects");

    open(&mut model);
    let opened = dialog(&model);
    assert_eq!(opened.worker(), &worker_b, "case=own-worker");
    assert_eq!(opened.worker_title(), "build-02", "case=own-title");
    assert!(!opened.pending(), "case=own-idle");
    assert_eq!(opened.error(), None, "case=no-foreign-error");

    // Worker B submits independently while worker A's create is in flight.
    submit(&mut model, "Beta", "/work/beta");
    assert!(dialog(&model).pending(), "case=b-pending");
    let error = model
        .route_input(chrome(ChromeInput::SubmitProjectCreate(fields(
            "Beta 2",
            "/work/beta2",
        ))))
        .expect_err("b duplicate while pending");
    assert_eq!(error, DeckInputError::Busy, "case=b-duplicate-busy");
}

#[test]
fn outcome_from_worker_a_never_closes_or_errors_worker_b_dialog() {
    let worker_a = worker("worker-a");
    let worker_b = worker("worker-b");
    let mut model = model_with(&worker_a, "build-01");
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "build-02", direct()));
    open(&mut model);
    submit(&mut model, "Apollo", "/work/apollo");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    model.select_worker(&worker_b).expect("worker b selects");
    open(&mut model);
    submit(&mut model, "Beta", "/work/beta");

    model.report_project_create_error(&worker_a, "project.duplicate_name");
    let after_error = dialog(&model);
    assert_eq!(after_error.worker(), &worker_b, "case=b-bound");
    assert_eq!(after_error.error(), None, "case=b-no-foreign-error");
    assert!(after_error.pending(), "case=b-still-pending");

    model.report_project_create_succeeded(&worker_a);
    let after_ok = dialog(&model);
    assert_eq!(after_ok.worker(), &worker_b, "case=b-not-closed");
    assert!(after_ok.pending(), "case=b-still-pending-after-a-ok");

    model.report_project_create_error(&worker_b, "project.invalid_folder");
    let after_b_error = dialog(&model);
    assert_eq!(
        after_b_error.error(),
        Some("project.invalid_folder"),
        "case=b-own-error"
    );
    assert!(!after_b_error.pending(), "case=b-pending-cleared");

    model.report_project_create_succeeded(&worker_b);
    assert_eq!(
        model.shell_frame().project_create(),
        &ProjectCreateFrame::Closed,
        "case=b-ok-closes"
    );
}

#[test]
fn open_while_dialog_already_open_preserves_binding_and_state() {
    let worker_a = worker("worker-a");
    let worker_b = worker("worker-b");
    let mut model = model_with(&worker_a, "build-01");
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "build-02", direct()));
    open(&mut model);
    submit(&mut model, "Apollo", "/work/apollo");
    model.report_project_create_error(&worker_a, "project.duplicate_name");
    let before = dialog(&model);

    model.select_worker(&worker_b).expect("worker b selects");
    open(&mut model);
    let after = dialog(&model);
    assert_eq!(after.worker(), &worker_a, "case=keeps-bound-worker");
    assert_eq!(after.worker_title(), "build-01", "case=keeps-bound-title");
    assert_eq!(after.error(), before.error(), "case=keeps-dialog-state");
    assert_eq!(after.pending(), before.pending(), "case=keeps-pending");
}

#[test]
fn reopening_worker_a_after_switching_keeps_only_its_own_pending() {
    let worker_a = worker("worker-a");
    let worker_b = worker("worker-b");
    let mut model = model_with(&worker_a, "build-01");
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "build-02", direct()));
    open(&mut model);
    submit(&mut model, "Apollo", "/work/apollo");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    model.select_worker(&worker_b).expect("worker b selects");
    open(&mut model);
    assert!(!dialog(&model).pending(), "case=b-not-inheriting-a");
    model
        .route_input(chrome(ChromeInput::CloseProjectCreate))
        .expect("close routes");
    model.select_worker(&worker_a).expect("worker a selects");
    open(&mut model);
    let reopened = dialog(&model);
    assert_eq!(reopened.worker(), &worker_a, "case=a-worker");
    assert!(reopened.pending(), "case=a-pending-kept");
    let error = model
        .route_input(chrome(ChromeInput::SubmitProjectCreate(fields(
            "Again",
            "/work/again",
        ))))
        .expect_err("a duplicate while pending");
    assert_eq!(error, DeckInputError::Busy, "case=a-busy");
}

#[test]
fn fields_validate_only_the_project_create_field_bounds() {
    let max_name = "n".repeat(PRJ_MAX_NAME_BYTES);
    let max_folder = format!("/{}", "f".repeat(PRJ_MAX_FOLDER_BYTES - 1));
    let accepted = ProjectCreateFields::try_new(max_name.clone(), max_folder.clone())
        .expect("at-bound fields are accepted");
    assert_eq!(accepted.name().len(), PRJ_MAX_NAME_BYTES);
    assert_eq!(accepted.folder().len(), PRJ_MAX_FOLDER_BYTES);

    assert_eq!(
        ProjectCreateFields::try_new("n".repeat(PRJ_MAX_NAME_BYTES + 1), "/w"),
        Err(ProjectError::BoundsExceeded),
        "case=over-name"
    );
    assert_eq!(
        ProjectCreateFields::try_new("w", format!("/{}", "f".repeat(PRJ_MAX_FOLDER_BYTES))),
        Err(ProjectError::BoundsExceeded),
        "case=over-folder"
    );

    // Empty names (14-project.md open question) and relative folders (worker
    // row 4) stay representable; the worker owns those checks (PS-12).
    assert_eq!(
        ProjectCreateFields::try_new("", "relative/path")
            .expect("worker owns empty-name and folder checks")
            .name(),
        ""
    );
}
