//! Project-tree extraction, replacement, fallback, and worker isolation tests.

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};

use crate::{
    DeckModel, DeckModelError, LinkPath, LinkState, ProjectTreeRow, WorkerConfig, WorkerId,
};

const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const PROJECT_C: &str = "cccccccccccccccccccccccccccccccc";
const UNKNOWN_D: &str = "dddddddddddddddddddddddddddddddd";
const UNKNOWN_E: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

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

fn model_with(id: &WorkerId) -> DeckModel {
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(
        id.clone(),
        id.as_str(),
        LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        },
    ));
    model
}

fn ingested() -> (DeckModel, WorkerId) {
    let worker = worker("worker-a");
    let mut model = model_with(&worker);
    assert!(
        !model.projects_confirmed(&worker),
        "case=before_first_snapshot"
    );
    model
        .ingest_projects(
            &worker,
            &projects(&[
                (PROJECT_A, project("Alpha", "/work/alpha", 2.0)),
                (PROJECT_B, project("Beta", "/work/beta", 1.0)),
                (PROJECT_C, project("Empty", "/work/empty", 3.0)),
            ]),
        )
        .expect("valid projects");
    assert!(
        model.projects_confirmed(&worker),
        "case=after_first_snapshot"
    );
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session("s-second", PROJECT_A, "Second"),
                session("s-first", PROJECT_A, "First"),
                session("s-beta", PROJECT_B, "Beta session"),
            ]),
        )
        .expect("valid workspace");
    (model, worker)
}

fn known(row: &ProjectTreeRow) -> (&str, &str, &str) {
    let ProjectTreeRow::Known(row) = row else {
        panic!("expected a known project row");
    };
    (row.id(), row.name(), row.folder())
}

#[test]
fn projects_sort_by_created_and_keep_zero_session_rows() {
    let (model, worker) = ingested();

    let tree = model.project_tree(&worker).expect("worker tree");
    let ids: Vec<&str> = tree.rows().iter().map(ProjectTreeRow::id).collect();

    assert_eq!(ids, [PROJECT_B, PROJECT_A, PROJECT_C]);
    assert_eq!(known(&tree.rows()[0]).1, "Beta");
    assert_eq!(known(&tree.rows()[1]).1, "Alpha");
    assert_eq!(known(&tree.rows()[2]).1, "Empty");
    assert!(tree.rows()[2].sessions().is_empty(), "case=zero-sessions");
}

#[test]
fn sessions_group_in_workspace_order_under_their_project() {
    let (model, worker) = ingested();

    let tree = model.project_tree(&worker).expect("worker tree");
    let alpha = &tree.rows()[1];
    let sessions: Vec<(&str, &str)> = alpha
        .sessions()
        .iter()
        .map(|session| (session.id(), session.title()))
        .collect();

    assert_eq!(
        sessions,
        [("s-second", "Second"), ("s-first", "First")],
        "case=workspace-order"
    );
    assert_eq!(tree.rows()[0].sessions()[0].id(), "s-beta");
}

#[test]
fn sessions_of_unknown_projects_get_synthetic_rows_after_known_projects() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker);
    model
        .ingest_projects(
            &worker,
            &projects(&[(PROJECT_A, project("Alpha", "/work/alpha", 1.0))]),
        )
        .expect("valid projects");
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                session("s-e", UNKNOWN_E, "E session"),
                session("s-known", PROJECT_A, "Known session"),
                session("s-d", UNKNOWN_D, "D session"),
            ]),
        )
        .expect("valid workspace");

    let tree = model.project_tree(&worker).expect("worker tree");
    let ids: Vec<&str> = tree.rows().iter().map(ProjectTreeRow::id).collect();

    assert_eq!(ids, [PROJECT_A, UNKNOWN_D, UNKNOWN_E]);
    assert!(tree.rows()[1].is_unknown());
    assert!(tree.rows()[2].is_unknown());
    let ProjectTreeRow::Unknown(unknown_d) = &tree.rows()[1] else {
        panic!("expected a synthetic project row");
    };
    assert_eq!(unknown_d.sessions()[0].id(), "s-d");
    assert_eq!(tree.rows()[2].sessions()[0].id(), "s-e");
}

#[test]
fn an_empty_projects_snapshot_with_an_empty_workspace_projects_no_rows() {
    let worker = worker("worker-a");
    let mut model = model_with(&worker);
    model
        .ingest_projects(&worker, &projects(&[]))
        .expect("empty projects are valid");
    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("empty workspace is valid");

    let tree = model.project_tree(&worker).expect("worker tree");

    assert!(tree.is_empty());
}

#[test]
fn a_valid_projects_snapshot_replaces_the_prior_one() {
    let (mut model, worker) = ingested();
    model
        .ingest_projects(
            &worker,
            &projects(&[(PROJECT_C, project("Only", "/work/only", 9.0))]),
        )
        .expect("replacement is valid");

    let tree = model.project_tree(&worker).expect("worker tree");
    let ids: Vec<&str> = tree.rows().iter().map(ProjectTreeRow::id).collect();

    assert_eq!(ids, [PROJECT_C, PROJECT_A, PROJECT_B]);
    assert_eq!(tree.rows()[0].sessions().len(), 0, "case=known-empty");
    assert!(matches!(tree.rows()[1], ProjectTreeRow::Unknown(_)));
    assert!(matches!(tree.rows()[2], ProjectTreeRow::Unknown(_)));
}

#[test]
fn an_invalid_projects_snapshot_is_rejected_and_preserves_the_prior_one() {
    let (mut model, worker) = ingested();
    let before = model.project_tree(&worker).expect("worker tree");
    let invalid = projects(&[(
        PROJECT_A,
        object(
            "project",
            &[
                ("name", Node::string("Broken")),
                ("folder", Node::string("relative")),
                ("created", Node::number(4.0).expect("finite")),
            ],
        ),
    )]);

    let error = model
        .ingest_projects(&worker, &invalid)
        .expect_err("relative folders are invalid");

    assert_eq!(error, DeckModelError::InvalidProjectsSnapshot);
    assert_eq!(model.project_tree(&worker), Some(before));
}

#[test]
fn project_trees_are_isolated_per_worker() {
    let first = worker("worker-a");
    let second = worker("worker-b");
    let mut model = model_with(&first);
    model.upsert_worker(WorkerConfig::new(
        second.clone(),
        "second",
        LinkState::Offline { code: "down" },
    ));
    model
        .ingest_projects(
            &first,
            &projects(&[(PROJECT_A, project("Alpha", "/work/alpha", 1.0))]),
        )
        .expect("first projects");
    model
        .ingest_projects(
            &second,
            &projects(&[(PROJECT_B, project("Beta", "/work/beta", 1.0))]),
        )
        .expect("second projects");
    model
        .ingest_workspace(
            &first,
            &workspace(vec![session("s-first", PROJECT_A, "First")]),
        )
        .expect("first workspace");

    assert_eq!(
        model.project_tree(&first).expect("first tree").rows()[0].id(),
        PROJECT_A
    );
    assert_eq!(
        model.project_tree(&second).expect("second tree").rows()[0].id(),
        PROJECT_B
    );
    assert!(
        model.project_tree(&second).expect("second tree").rows()[0]
            .sessions()
            .is_empty(),
        "case=no-cross-worker-session"
    );
}

#[test]
fn an_invalid_workspace_snapshot_preserves_project_grouping_state() {
    let (mut model, worker) = ingested();
    let before = model.project_tree(&worker).expect("worker tree");
    let mut broken = session("broken", PROJECT_A, "Broken");
    if let Node::Object(object) = &mut broken {
        object.fields.remove("project");
    }

    let error = model
        .ingest_workspace(&worker, &workspace(vec![broken]))
        .expect_err("project is required");

    assert_eq!(error, DeckModelError::InvalidWorkspaceSnapshot);
    assert_eq!(model.project_tree(&worker), Some(before));
}
