//! App-picker surface, target validation, pending/error lifecycle, and
//! confirmed-state queries (`docs/specs/ui/08-app-picker.md`, AP-1..AP-26).

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};

use crate::{
    AppPickerEntry, AppPickerFrame, AppPickerTarget, ChromeInput, DeckInputError, DeckModel,
    InputRoute, LinkPath, LinkState, ShellInput, WorkerConfig, WorkerId,
};

const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SAMPLE: &str = "dev.lattice.sample";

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

fn tab(id: &str, title: &str) -> Node {
    object(
        "tab",
        &[
            ("id", Node::string(id)),
            ("title", Node::string(title)),
            ("placements", Node::List(Vec::new())),
        ],
    )
}

fn session(id: &str, project: &str, title: &str, tabs: Vec<Node>) -> Node {
    object(
        "session",
        &[
            ("id", Node::string(id)),
            ("project", Node::string(project)),
            ("title", Node::string(title)),
            ("tabs", Node::List(tabs)),
        ],
    )
}

fn workspace(sessions: Vec<Node>) -> Node {
    object("workspace", &[("sessions", Node::List(sessions))])
}

fn worker_id(id: &str) -> WorkerId {
    WorkerId::new(id).expect("valid worker id")
}

fn direct() -> LinkState {
    LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 1,
    }
}

fn model_with(base: &WorkerId) -> DeckModel {
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(base.clone(), base.as_str(), direct()));
    model.set_picker_entries(vec![AppPickerEntry::new(SAMPLE, "Sample")]);
    model
        .ingest_projects(
            base,
            &projects(&[
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
            ]),
        )
        .expect("valid projects");
    model
        .ingest_workspace(
            base,
            &workspace(vec![
                session("s1", PROJECT_A, "One", vec![tab("t1", "A")]),
                session("s2", PROJECT_B, "Two", vec![tab("t2", "B")]),
            ]),
        )
        .expect("valid workspace");
    model
}

fn open(model: &mut DeckModel, target: AppPickerTarget) -> Result<InputRoute, DeckInputError> {
    let input = ChromeInput::OpenAppPicker(target);
    let route = model.route_input(ShellInput::Chrome(input.clone()))?;
    assert_eq!(route, InputRoute::Chrome(input), "case=open-route");
    Ok(route)
}

fn close(model: &mut DeckModel) {
    model
        .route_input(ShellInput::Chrome(ChromeInput::CloseAppPicker))
        .expect("close routes");
}

fn submit(model: &mut DeckModel, app: &str) -> Result<InputRoute, DeckInputError> {
    model.route_input(ShellInput::Chrome(ChromeInput::SubmitAppPickerEntry {
        app: app.to_owned(),
    }))
}

fn dialog(model: &DeckModel) -> crate::AppPickerDialogFrame {
    match model.shell_frame().app_picker() {
        AppPickerFrame::Open(dialog) => dialog.clone(),
        AppPickerFrame::Closed => panic!("expected open picker"),
    }
}

#[test]
fn entries_are_host_supplied_and_default_to_empty() {
    let mut default = DeckModel::default();
    assert!(default.picker_entries().is_empty(), "case=default-empty");
    let worker = worker_id("worker-a");
    default.upsert_worker(WorkerConfig::new(worker.clone(), "a", direct()));
    default
        .ingest_workspace(
            &worker,
            &workspace(vec![session("s1", PROJECT_A, "One", vec![tab("t1", "A")])]),
        )
        .expect("workspace");
    open(&mut default, AppPickerTarget::new_tab("s1")).expect("open");
    assert!(dialog(&default).entries().is_empty(), "case=no-entries");

    let mut model = model_with(&worker);
    open(&mut model, AppPickerTarget::new_tab("s1")).expect("open");
    let entries = dialog(&model).entries().to_vec();
    assert_eq!(
        entries,
        [AppPickerEntry::new(SAMPLE, "Sample")],
        "case=host-entries"
    );
}

#[test]
fn open_validates_targets_against_confirmed_workspace_without_mutating_state() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    let before = model.shell_frame().workspace().clone();

    open(&mut model, AppPickerTarget::new_tab("s1")).expect("new tab opens");
    let picker = dialog(&model);
    assert_eq!(picker.worker(), &worker, "case=worker");
    assert_eq!(picker.target().session(), Some("s1"), "case=new-target");
    assert_eq!(picker.target().tab(), None, "case=new-tab-absent");
    assert!(!picker.pending(), "case=idle-pending");
    assert_eq!(picker.error(), None, "case=idle-error");
    assert_eq!(
        model.shell_frame().workspace(),
        &before,
        "case=no-optimistic-workspace"
    );

    close(&mut model);
    assert_eq!(*model.shell_frame().app_picker(), AppPickerFrame::Closed);
    open(&mut model, AppPickerTarget::existing_tab("t2")).expect("existing tab opens");
    let picker = dialog(&model);
    assert_eq!(picker.target().tab(), Some("t2"), "case=existing-target");
    assert_eq!(picker.target().session(), None, "case=existing-session");

    for (case, target) in [
        ("unknown-session", AppPickerTarget::new_tab("absent")),
        ("unknown-tab", AppPickerTarget::existing_tab("absent")),
        ("empty-session", AppPickerTarget::new_tab("")),
        ("empty-tab", AppPickerTarget::existing_tab("")),
    ] {
        close(&mut model);
        let error = open(&mut model, target).expect_err("absent target is refused");
        assert_eq!(error, DeckInputError::UnknownChromeTarget, "case={case}");
        assert_eq!(
            *model.shell_frame().app_picker(),
            AppPickerFrame::Closed,
            "case={case}:closed"
        );
    }

    let empty = DeckModel::default();
    let mut empty = empty;
    assert!(
        open(&mut empty, AppPickerTarget::new_tab("s1")).is_err(),
        "case=no-active-worker"
    );
    let mut no_sessions = model_with(&worker);
    no_sessions
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("empty workspace");
    assert!(
        open(&mut no_sessions, AppPickerTarget::new_tab("s1")).is_err(),
        "case=no-session"
    );
}

#[test]
fn target_project_resolves_from_confirmed_workspace() {
    let worker = worker_id("worker-a");
    let model = model_with(&worker);
    assert_eq!(
        model.target_project(&worker, &AppPickerTarget::new_tab("s1")),
        Some(PROJECT_A),
        "case=new-tab-session-project"
    );
    assert_eq!(
        model.target_project(&worker, &AppPickerTarget::existing_tab("t2")),
        Some(PROJECT_B),
        "case=existing-tab-project"
    );
    assert_eq!(
        model.target_project(&worker, &AppPickerTarget::new_tab("absent")),
        None,
        "case=absent-session"
    );
    assert_eq!(
        model.target_project(&worker, &AppPickerTarget::existing_tab("absent")),
        None,
        "case=absent-tab"
    );
    let other = worker_id("worker-b");
    assert_eq!(
        model.target_project(&other, &AppPickerTarget::new_tab("s1")),
        None,
        "case=unknown-worker"
    );
}

#[test]
fn submit_sets_pending_refuses_duplicates_and_never_mutates_workspace() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    let before = model.shell_frame().workspace().clone();

    assert_eq!(
        submit(&mut model, SAMPLE).expect_err("closed picker refuses"),
        DeckInputError::UnknownChromeTarget,
        "case=closed"
    );
    open(&mut model, AppPickerTarget::new_tab("s1")).expect("open");
    assert_eq!(
        submit(&mut model, "dev.lattice.unknown").expect_err("unknown entry refuses"),
        DeckInputError::UnknownChromeTarget,
        "case=unknown-entry"
    );
    assert!(!dialog(&model).pending(), "case=unknown-entry-not-pending");

    submit(&mut model, SAMPLE).expect("submit accepted");
    let picker = dialog(&model);
    assert!(picker.pending(), "case=pending");
    assert_eq!(picker.error(), None, "case=no-error");
    assert!(model.app_picker_pending(&worker), "case=model-pending");
    assert_eq!(
        model.shell_frame().workspace(),
        &before,
        "case=no-optimistic-placement"
    );

    assert_eq!(
        submit(&mut model, SAMPLE).expect_err("duplicate refused"),
        DeckInputError::Busy,
        "case=duplicate-busy"
    );
    assert!(dialog(&model).pending(), "case=still-pending");
    assert_eq!(
        model.shell_frame().workspace(),
        &before,
        "case=still-no-optimistic-placement"
    );
}

#[test]
fn unusable_link_records_app_offline_without_pending() {
    let worker = worker_id("worker-a");
    for link in [
        LinkState::Connecting,
        LinkState::Offline { code: "down" },
        LinkState::Asleep,
    ] {
        let mut model = model_with(&worker);
        model
            .set_link(&worker, link.clone())
            .expect("worker exists");
        open(&mut model, AppPickerTarget::existing_tab("t1")).expect("open offline");
        let error = submit(&mut model, SAMPLE).expect_err("offline refuses");
        assert_eq!(error, DeckInputError::LinkUnusable, "case={link:?}");
        let picker = dialog(&model);
        assert_eq!(picker.error(), Some("app.offline"), "case={link:?}:code");
        assert!(!picker.pending(), "case={link:?}:not-pending");
        assert!(!model.app_picker_pending(&worker), "case={link:?}:model");
    }
    for link in [
        direct(),
        LinkState::Stalled {
            path: LinkPath::Direct,
        },
    ] {
        let mut model = model_with(&worker);
        model.set_link(&worker, link).expect("worker exists");
        open(&mut model, AppPickerTarget::existing_tab("t1")).expect("open");
        submit(&mut model, SAMPLE).expect("usable link accepts");
        assert!(dialog(&model).pending());
    }
}

#[test]
fn missing_target_on_submit_records_target_code_without_pending() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    open(&mut model, AppPickerTarget::new_tab("s1")).expect("open");
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![session("s2", PROJECT_B, "Two", vec![tab("t2", "B")])]),
        )
        .expect("workspace without s1");
    let error = submit(&mut model, SAMPLE).expect_err("target vanished");
    assert_eq!(error, DeckInputError::UnknownChromeTarget, "case=new-tab");
    let picker = dialog(&model);
    assert_eq!(picker.error(), Some("app.no_session"), "case=new-code");
    assert!(!picker.pending(), "case=new-not-pending");

    let mut existing = model_with(&worker);
    open(&mut existing, AppPickerTarget::existing_tab("t1")).expect("open");
    existing
        .ingest_workspace(
            &worker,
            &workspace(vec![session("s2", PROJECT_B, "Two", vec![tab("t2", "B")])]),
        )
        .expect("workspace without t1");
    let error = submit(&mut existing, SAMPLE).expect_err("target vanished");
    assert_eq!(error, DeckInputError::UnknownChromeTarget, "case=existing");
    let picker = dialog(&existing);
    assert_eq!(picker.error(), Some("app.no_tab"), "case=existing-code");
    assert!(!picker.pending(), "case=existing-not-pending");
}

#[test]
fn failure_keeps_picker_open_resubmit_clears_error_and_created_closes() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    let before = model.shell_frame().workspace().clone();
    open(&mut model, AppPickerTarget::new_tab("s1")).expect("open");
    submit(&mut model, SAMPLE).expect("submit");
    model.report_app_picker_error(&worker, "app.unknown_app");
    let picker = dialog(&model);
    assert_eq!(picker.error(), Some("app.unknown_app"), "case=error");
    assert!(!picker.pending(), "case=pending-cleared");
    assert!(!model.app_picker_pending(&worker), "case=model-cleared");
    assert_eq!(
        model.shell_frame().workspace(),
        &before,
        "case=no-optimistic-row-on-failure"
    );

    // Late or duplicate reports for a settled create are dropped.
    model.report_app_picker_error(&worker, "app.limit_reached");
    assert_eq!(
        dialog(&model).error(),
        Some("app.unknown_app"),
        "case=late-error-dropped"
    );

    submit(&mut model, SAMPLE).expect("resubmit accepted");
    assert_eq!(dialog(&model).error(), None, "case=resubmit-clears-error");
    assert!(dialog(&model).pending(), "case=resubmit-pending");
    model.report_app_picker_succeeded(&worker);
    assert!(dialog(&model).pending(), "case=success-keeps-pending");
    assert_eq!(dialog(&model).error(), None, "case=success-no-error");
    model.report_app_picker_created(&worker, None);
    assert_eq!(
        *model.shell_frame().app_picker(),
        AppPickerFrame::Closed,
        "case=created-closes"
    );
    assert!(!model.app_picker_pending(&worker), "case=created-clears");
    model.report_app_picker_error(&worker, "app.late");
    assert_eq!(
        *model.shell_frame().app_picker(),
        AppPickerFrame::Closed,
        "case=late-error-after-created-dropped"
    );
}

#[test]
fn created_report_activates_the_created_tab_in_its_session() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session("s1", PROJECT_A, "One", vec![tab("t1", "A")]),
                session("s2", PROJECT_B, "Two", vec![tab("t2", "B"), tab("t3", "C")]),
            ]),
        )
        .expect("workspace with new tab");
    assert_eq!(
        model
            .shell_frame()
            .workspace()
            .selected_session()
            .map(|session| session.id()),
        Some("s1"),
        "case=initially-s1"
    );
    open(&mut model, AppPickerTarget::existing_tab("t3")).expect("open");
    submit(&mut model, SAMPLE).expect("submit");
    model.report_app_picker_created(&worker, Some("t3"));
    let frame = model.shell_frame();
    assert_eq!(
        frame
            .workspace()
            .selected_session()
            .map(|session| session.id()),
        Some("s2"),
        "case=selects-created-tab-session"
    );
    assert_eq!(
        frame.workspace().active_tab().map(|tab| tab.id()),
        Some("t3"),
        "case=activates-created-tab"
    );

    open(&mut model, AppPickerTarget::new_tab("s1")).expect("reopen");
    submit(&mut model, SAMPLE).expect("resubmit");
    model.report_app_picker_created(&worker, Some("absent"));
    let frame = model.shell_frame();
    assert_eq!(
        frame
            .workspace()
            .selected_session()
            .map(|session| session.id()),
        Some("s2"),
        "case=absent-tab-keeps-selection"
    );
    assert_eq!(
        frame.workspace().active_tab().map(|tab| tab.id()),
        Some("t3"),
        "case=absent-tab-keeps-active"
    );
}

#[test]
fn closing_keeps_pending_and_reopening_shows_waiting_and_clears_error() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    open(&mut model, AppPickerTarget::new_tab("s1")).expect("open");
    submit(&mut model, SAMPLE).expect("submit");
    close(&mut model);
    assert_eq!(*model.shell_frame().app_picker(), AppPickerFrame::Closed);

    open(&mut model, AppPickerTarget::new_tab("s2")).expect("reopen");
    let picker = dialog(&model);
    assert!(picker.pending(), "case=reopened-pending");
    assert_eq!(picker.error(), None, "case=reopened-no-error");
    assert_eq!(
        picker.target().session(),
        Some("s2"),
        "case=reopened-target"
    );

    model.report_app_picker_error(&worker, "app.limit_reached");
    assert!(!dialog(&model).pending(), "case=settled-pending");
    assert_eq!(
        dialog(&model).error(),
        Some("app.limit_reached"),
        "case=settled-error"
    );
    close(&mut model);
    open(&mut model, AppPickerTarget::existing_tab("t1")).expect("reopen after error");
    assert!(!dialog(&model).pending(), "case=reopen-not-pending");
    assert_eq!(dialog(&model).error(), None, "case=reopen-clears-error");

    submit(&mut model, SAMPLE).expect("resubmit");
    close(&mut model);
    model.report_app_picker_error(&worker, "app.unknown_app");
    open(&mut model, AppPickerTarget::existing_tab("t2")).expect("reopen after closed outcome");
    assert!(
        !dialog(&model).pending(),
        "case=closed-outcome-clears-pending"
    );
    assert_eq!(
        dialog(&model).error(),
        None,
        "case=closed-outcome-error-dropped"
    );
}

#[test]
fn outcomes_are_worker_bound() {
    let worker_a = worker_id("worker-a");
    let worker_b = worker_id("worker-b");
    let mut model = model_with(&worker_a);
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "worker-b", direct()));
    model
        .ingest_projects(
            &worker_b,
            &projects(&[(PROJECT_A, project("Alpha", "/work/alpha", 1.0))]),
        )
        .expect("b projects");
    model
        .ingest_workspace(
            &worker_b,
            &workspace(vec![session("sb", PROJECT_A, "B", vec![tab("tb", "B")])]),
        )
        .expect("b workspace");
    open(&mut model, AppPickerTarget::new_tab("s1")).expect("open a");
    submit(&mut model, SAMPLE).expect("submit a");

    model.report_app_picker_error(&worker_b, "app.unknown_app");
    assert!(
        model.app_picker_pending(&worker_a),
        "case=other-worker-error-keeps-pending"
    );
    assert_eq!(dialog(&model).error(), None, "case=other-worker-no-error");

    close(&mut model);
    model.select_worker(&worker_b).expect("select b");
    assert!(
        open(&mut model, AppPickerTarget::new_tab("sb")).is_ok(),
        "case=b-opens"
    );
    assert!(!dialog(&model).pending(), "case=b-not-pending");
    model.report_app_picker_error(&worker_a, "app.unknown_app");
    assert_eq!(dialog(&model).error(), None, "case=b-not-changed-by-a");
    assert!(
        !model.app_picker_pending(&worker_a),
        "case=a-pending-cleared"
    );
}
