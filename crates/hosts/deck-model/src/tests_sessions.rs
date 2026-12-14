//! Session create, selection, and active-tab tests (07-projects.md
//! PS-13..PS-18, PS-37..PS-58; 01-workspace.md WS-26, WS-30).

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};

use crate::{
    ChromeInput, DeckInputError, DeckModel, InputRoute, LinkPath, LinkState, SessionCreateFrame,
    ShellInput, WorkerConfig, WorkerId, WorkspaceFrame,
};

const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const UNKNOWN_D: &str = "dddddddddddddddddddddddddddddddd";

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

fn session_with_tabs(id: &str, project: &str, title: &str, tabs: Vec<Node>) -> Node {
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

fn session(id: &str, project: &str, title: &str) -> Node {
    session_with_tabs(id, project, title, Vec::new())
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
    model
}

fn confirmed_projects(model: &mut DeckModel, worker: &WorkerId) {
    model
        .ingest_projects(
            worker,
            &projects(&[
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
            ]),
        )
        .expect("valid projects");
}

fn submit(
    model: &mut DeckModel,
    worker: &WorkerId,
    project: &str,
) -> Result<InputRoute, DeckInputError> {
    let input = ChromeInput::SubmitSessionCreate {
        worker: worker.clone(),
        project: project.to_owned(),
    };
    model.route_input(ShellInput::Chrome(input))
}

fn select_session(
    model: &mut DeckModel,
    worker: &WorkerId,
    session_id: &str,
) -> Result<InputRoute, DeckInputError> {
    let input = ChromeInput::SelectSession {
        worker: worker.clone(),
        session_id: session_id.to_owned(),
    };
    model.route_input(ShellInput::Chrome(input))
}

fn select_tab(
    model: &mut DeckModel,
    worker: &WorkerId,
    tab_id: &str,
) -> Result<InputRoute, DeckInputError> {
    let input = ChromeInput::SelectTab {
        worker: worker.clone(),
        tab_id: tab_id.to_owned(),
    };
    model.route_input(ShellInput::Chrome(input))
}

fn selected_id(workspace: &WorkspaceFrame) -> Option<&str> {
    workspace.selected_session().map(|session| session.id())
}

fn active_tab_id(workspace: &WorkspaceFrame) -> Option<&str> {
    workspace.active_tab().map(|tab| tab.id())
}

#[test]
fn session_create_requires_known_project_and_usable_link() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    confirmed_projects(&mut model, &worker);

    let error = submit(&mut model, &worker, UNKNOWN_D)
        .expect_err("a project absent from /projects is unknown");
    assert_eq!(error, DeckInputError::UnknownChromeTarget, "case=unknown");
    assert_eq!(
        model.shell_frame().session_create(UNKNOWN_D),
        SessionCreateFrame::default(),
        "case=no-state-for-unknown"
    );

    let unusable = [
        LinkState::Connecting,
        LinkState::Offline { code: "down" },
        LinkState::Asleep,
    ];
    for link in unusable {
        let mut model = model_with(&worker);
        confirmed_projects(&mut model, &worker);
        model
            .set_link(&worker, link.clone())
            .expect("worker exists");
        let error =
            submit(&mut model, &worker, PROJECT_A).expect_err("unusable link refuses the create");
        assert_eq!(error, DeckInputError::LinkUnusable, "case={link:?}:refused");
        assert_eq!(
            model.shell_frame().session_create(PROJECT_A),
            SessionCreateFrame::failed("session.offline"),
            "case={link:?}:offline-code"
        );
    }

    for link in [
        direct(),
        LinkState::Stalled {
            path: LinkPath::Direct,
        },
    ] {
        let mut model = model_with(&worker);
        confirmed_projects(&mut model, &worker);
        model
            .set_link(&worker, link.clone())
            .expect("worker exists");
        submit(&mut model, &worker, PROJECT_A).expect("usable link accepts");
        assert_eq!(
            model.shell_frame().session_create(PROJECT_A),
            SessionCreateFrame::pending_state(),
            "case={link:?}:pending"
        );
    }
}

#[test]
fn session_create_waits_without_optimistic_row_and_refuses_duplicates() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    confirmed_projects(&mut model, &worker);
    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("empty workspace");

    submit(&mut model, &worker, PROJECT_A).expect("first submit accepted");
    let frame = model.shell_frame();
    assert_eq!(
        frame.session_create(PROJECT_A),
        SessionCreateFrame::pending_state(),
        "case=pending"
    );
    assert!(
        frame.workspace().sessions().is_empty(),
        "case=no-session-row"
    );
    assert!(
        frame.projects().rows()[0].sessions().is_empty(),
        "case=no-tree-row"
    );

    let error = submit(&mut model, &worker, PROJECT_A).expect_err("duplicate is refused");
    assert_eq!(error, DeckInputError::Busy, "case=busy");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::pending_state(),
        "case=still-pending"
    );
    submit(&mut model, &worker, PROJECT_B).expect("other project is independent");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_B),
        SessionCreateFrame::pending_state(),
        "case=other-pending"
    );
}

#[test]
fn session_create_rejection_clears_pending_and_resubmit_clears_error() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    confirmed_projects(&mut model, &worker);
    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("empty workspace");
    submit(&mut model, &worker, PROJECT_A).expect("submit");
    let tree_before = model.project_tree(&worker).expect("worker tree");

    model.report_session_create_error(&worker, PROJECT_A, "session.bounds_exceeded");
    let frame = model.shell_frame();
    assert_eq!(
        frame.session_create(PROJECT_A),
        SessionCreateFrame::failed("session.bounds_exceeded"),
        "case=failed-code"
    );
    assert_eq!(
        model.project_tree(&worker).expect("worker tree"),
        tree_before,
        "case=tree-kept"
    );

    submit(&mut model, &worker, PROJECT_A).expect("resubmit accepted");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::pending_state(),
        "case=resubmit-clears-error"
    );
    model.report_session_create_succeeded(&worker, PROJECT_A);
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=success-clears-state"
    );
    assert!(
        model.shell_frame().workspace().sessions().is_empty(),
        "case=no-optimistic-row"
    );

    model
        .ingest_workspace(
            &worker,
            &workspace(vec![session("s-new", PROJECT_A, "Untitled")]),
        )
        .expect("confirmed workspace");
    let frame = model.shell_frame();
    let rows = frame.projects().rows();
    assert_eq!(rows[0].sessions().len(), 1, "case=confirmed-row-appears");
    assert_eq!(rows[0].sessions()[0].id(), "s-new");
}

#[test]
fn session_create_late_outcomes_are_dropped() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    confirmed_projects(&mut model, &worker);

    model.report_session_create_error(&worker, PROJECT_A, "session.offline");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=idle-error-dropped"
    );
    model.report_session_create_succeeded(&worker, PROJECT_A);
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=idle-success-dropped"
    );

    submit(&mut model, &worker, PROJECT_A).expect("submit");
    model.report_session_create_succeeded(&worker, PROJECT_A);
    model.report_session_create_error(&worker, PROJECT_A, "session.outcome_unknown");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=late-error-dropped"
    );
    model.report_session_create_succeeded(&worker, PROJECT_A);
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=late-success-dropped"
    );
}

#[test]
fn session_create_outcomes_are_isolated_per_worker_and_project() {
    let worker_a = worker_id("worker-a");
    let worker_b = worker_id("worker-b");
    let mut model = model_with(&worker_a);
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "b", direct()));
    confirmed_projects(&mut model, &worker_a);
    confirmed_projects(&mut model, &worker_b);

    submit(&mut model, &worker_a, PROJECT_A).expect("a submit");
    submit(&mut model, &worker_b, PROJECT_A).expect("b submit");
    submit(&mut model, &worker_a, PROJECT_B).expect("a other project");

    model.report_session_create_error(&worker_a, PROJECT_A, "session.unknown_project");
    let frame = model.shell_frame();
    assert_eq!(
        frame.session_create(PROJECT_A),
        SessionCreateFrame::failed("session.unknown_project"),
        "case=a-error"
    );
    assert_eq!(
        frame.session_create(PROJECT_B),
        SessionCreateFrame::pending_state(),
        "case=a-other-still-pending"
    );
    model.select_worker(&worker_b).expect("select b");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::pending_state(),
        "case=b-unaffected"
    );
    model.report_session_create_succeeded(&worker_b, PROJECT_A);
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=b-success"
    );
}

#[test]
fn session_create_state_prunes_projects_removed_from_confirmed_state() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    confirmed_projects(&mut model, &worker);
    submit(&mut model, &worker, PROJECT_A).expect("submit pending");
    model
        .ingest_projects(&worker, &projects(&[]))
        .expect("empty projects");

    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::pending_state(),
        "case=pending-kept-until-outcome"
    );
    model.report_session_create_error(&worker, PROJECT_A, "session.outcome_unknown");
    assert_eq!(
        model.shell_frame().session_create(PROJECT_A),
        SessionCreateFrame::default(),
        "case=removed-project-drops-error"
    );
}

#[test]
fn workspace_defaults_select_first_session_and_first_tab() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session_with_tabs(
                    "s1",
                    PROJECT_A,
                    "First",
                    vec![tab("t1", "One"), tab("t2", "Two")],
                ),
                session_with_tabs("s2", PROJECT_B, "Second", vec![tab("t3", "Three")]),
            ]),
        )
        .expect("valid workspace");
    let frame = model.shell_frame();
    let projection = frame.workspace();
    assert_eq!(projection.sessions().len(), 2, "case=all-sessions-kept");
    assert_eq!(selected_id(projection), Some("s1"), "case=first-selected");
    assert_eq!(
        active_tab_id(projection),
        Some("t1"),
        "case=first-tab-active"
    );
    assert!(projection.sessions()[0].selected());
    assert!(projection.sessions()[0].tabs()[0].active());
    assert!(!projection.sessions()[0].tabs()[1].active());
    assert!(!projection.sessions()[1].selected());
    assert!(
        projection.sessions()[1]
            .tabs()
            .iter()
            .all(|tab| !tab.active())
    );
}

#[test]
fn select_session_and_tab_validate_against_confirmed_workspace() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session_with_tabs("s1", PROJECT_A, "One", vec![tab("t1", "A"), tab("t2", "B")]),
                session_with_tabs("s2", PROJECT_B, "Two", vec![tab("t3", "C"), tab("t4", "D")]),
            ]),
        )
        .expect("workspace");

    let routed = select_session(&mut model, &worker, "s2").expect("select s2");
    assert_eq!(
        routed,
        InputRoute::Chrome(ChromeInput::SelectSession {
            worker: worker.clone(),
            session_id: "s2".to_owned()
        }),
        "case=routes-chrome"
    );
    assert_eq!(selected_id(model.shell_frame().workspace()), Some("s2"));
    assert_eq!(
        active_tab_id(model.shell_frame().workspace()),
        Some("t3"),
        "case=first-tab-default"
    );

    let error = select_tab(&mut model, &worker, "t1").expect_err("tab of another session");
    assert_eq!(
        error,
        DeckInputError::UnknownChromeTarget,
        "case=wrong-session-tab"
    );
    select_tab(&mut model, &worker, "t4").expect("select t4");
    assert_eq!(active_tab_id(model.shell_frame().workspace()), Some("t4"));

    let error = select_session(&mut model, &worker, "absent").expect_err("unknown session");
    assert_eq!(
        error,
        DeckInputError::UnknownChromeTarget,
        "case=unknown-session"
    );
    let error = select_tab(&mut model, &worker, "absent").expect_err("unknown tab");
    assert_eq!(
        error,
        DeckInputError::UnknownChromeTarget,
        "case=unknown-tab"
    );
    let other = worker_id("other");
    let error = select_session(&mut model, &other, "s1").expect_err("unknown worker");
    assert_eq!(
        error,
        DeckInputError::UnknownChromeTarget,
        "case=unknown-worker"
    );
}

#[test]
fn selecting_session_restores_last_active_tab_and_worker_switch_preserves_it() {
    let worker_a = worker_id("worker-a");
    let worker_b = worker_id("worker-b");
    let mut model = model_with(&worker_a);
    model.upsert_worker(WorkerConfig::new(worker_b.clone(), "b", direct()));
    model
        .ingest_workspace(
            &worker_a,
            &workspace(vec![
                session_with_tabs("s1", PROJECT_A, "One", vec![tab("t1", "A"), tab("t2", "B")]),
                session_with_tabs("s2", PROJECT_A, "Two", vec![tab("t3", "C")]),
            ]),
        )
        .expect("workspace a");
    model
        .ingest_workspace(
            &worker_b,
            &workspace(vec![session_with_tabs(
                "s3",
                PROJECT_B,
                "Three",
                vec![tab("t5", "E"), tab("t6", "F")],
            )]),
        )
        .expect("workspace b");

    select_tab(&mut model, &worker_a, "t2").expect("select t2");
    select_session(&mut model, &worker_a, "s2").expect("select s2");
    assert_eq!(active_tab_id(model.shell_frame().workspace()), Some("t3"));
    select_session(&mut model, &worker_a, "s1").expect("select s1");
    assert_eq!(
        active_tab_id(model.shell_frame().workspace()),
        Some("t2"),
        "case=restored-per-session"
    );

    select_tab(&mut model, &worker_b, "t6").expect("select b t6");
    model.select_worker(&worker_b).expect("select worker b");
    assert_eq!(selected_id(model.shell_frame().workspace()), Some("s3"));
    assert_eq!(
        active_tab_id(model.shell_frame().workspace()),
        Some("t6"),
        "case=b-tab-preserved"
    );
    model.select_worker(&worker_a).expect("select worker a");
    assert_eq!(selected_id(model.shell_frame().workspace()), Some("s1"));
    assert_eq!(
        active_tab_id(model.shell_frame().workspace()),
        Some("t2"),
        "case=a-tab-preserved"
    );
}

#[test]
fn selection_falls_back_when_selected_session_or_tab_disappears() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session_with_tabs("s1", PROJECT_A, "One", vec![tab("t1", "A"), tab("t2", "B")]),
                session_with_tabs("s2", PROJECT_A, "Two", vec![tab("t3", "C")]),
            ]),
        )
        .expect("workspace");
    select_tab(&mut model, &worker, "t2").expect("select t2");
    select_session(&mut model, &worker, "s2").expect("select s2");

    model
        .ingest_workspace(
            &worker,
            &workspace(vec![session_with_tabs(
                "s1",
                PROJECT_A,
                "One",
                vec![tab("t1", "A"), tab("t2", "B")],
            )]),
        )
        .expect("s2 removed");
    let projection = model.shell_frame().workspace().clone();
    assert_eq!(selected_id(&projection), Some("s1"), "case=first-remaining");
    assert_eq!(
        active_tab_id(&projection),
        Some("t2"),
        "case=remembered-tab"
    );

    model
        .ingest_workspace(
            &worker,
            &workspace(vec![session_with_tabs(
                "s1",
                PROJECT_A,
                "One",
                vec![tab("t1", "A")],
            )]),
        )
        .expect("t2 removed");
    let projection = model.shell_frame().workspace().clone();
    assert_eq!(selected_id(&projection), Some("s1"));
    assert_eq!(
        active_tab_id(&projection),
        Some("t1"),
        "case=first-remaining-tab"
    );

    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("workspace cleared");
    let projection = model.shell_frame().workspace().clone();
    assert_eq!(selected_id(&projection), None, "case=no-session");
    assert_eq!(active_tab_id(&projection), None, "case=no-tab");
}

#[test]
fn selection_changes_leave_the_confirmed_workspace_unchanged() {
    let worker = worker_id("worker-a");
    let mut model = model_with(&worker);
    confirmed_projects(&mut model, &worker);
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session_with_tabs("s1", PROJECT_A, "One", vec![tab("t1", "A"), tab("t2", "B")]),
                session_with_tabs("s2", PROJECT_B, "Two", vec![tab("t3", "C")]),
            ]),
        )
        .expect("workspace");
    let tree_before = model.project_tree(&worker).expect("tree");
    let sessions_before: Vec<(String, Vec<String>)> = model
        .shell_frame()
        .workspace()
        .sessions()
        .iter()
        .map(|session| {
            (
                session.id().to_owned(),
                session
                    .tabs()
                    .iter()
                    .map(|tab| tab.id().to_owned())
                    .collect(),
            )
        })
        .collect();

    select_session(&mut model, &worker, "s2").expect("select s2");
    select_tab(&mut model, &worker, "t3").expect("select t3");
    let frame = model.shell_frame();
    let sessions_after: Vec<(String, Vec<String>)> = frame
        .workspace()
        .sessions()
        .iter()
        .map(|session| {
            (
                session.id().to_owned(),
                session
                    .tabs()
                    .iter()
                    .map(|tab| tab.id().to_owned())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        sessions_after, sessions_before,
        "case=shared-state-unchanged"
    );
    assert_eq!(
        model.project_tree(&worker).expect("tree"),
        tree_before,
        "case=tree-unchanged"
    );
}
