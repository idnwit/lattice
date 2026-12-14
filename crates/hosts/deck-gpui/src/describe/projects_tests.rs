use std::collections::BTreeMap;

use lattice_deck_model::{
    DeckModel, LinkPath, LinkState, ProjectTree, ProjectTreeRow, WorkerConfig, WorkerId,
};
use lattice_sync_state::{Node, ObjectNode};

use super::*;

const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const UNKNOWN: &str = "dddddddddddddddddddddddddddddddd";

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

fn workspace(sessions: Vec<(&str, &str, &str)>) -> Node {
    let sessions = sessions
        .into_iter()
        .map(|(id, project, title)| {
            object(
                "session",
                &[
                    ("id", Node::string(id)),
                    ("project", Node::string(project)),
                    ("title", Node::string(title)),
                    ("tabs", Node::List(Vec::new())),
                ],
            )
        })
        .collect::<Vec<_>>();
    object("workspace", &[("sessions", Node::List(sessions))])
}

fn model() -> (DeckModel, WorkerId) {
    let worker = WorkerId::new("b1").expect("worker id");
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(
        worker.clone(),
        "b1",
        LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        },
    ));
    (model, worker)
}

fn tree_of(model: &DeckModel, worker: &WorkerId) -> ProjectTree {
    model.project_tree(worker).expect("worker tree")
}

#[test]
fn unconfirmed_replica_hides_the_tree_and_empty_state() {
    let (model, worker) = model();
    assert!(!model.projects_confirmed(&worker));
    assert_eq!(
        describe_projects(&tree_of(&model, &worker), false),
        ProjectsBody::Hidden
    );
}

#[test]
fn confirmed_empty_replica_shows_the_empty_state() {
    let (mut model, worker) = model();
    model
        .ingest_projects(&worker, &projects(&[]))
        .expect("empty projects");
    model
        .ingest_workspace(&worker, &workspace(Vec::new()))
        .expect("empty workspace");
    assert!(model.projects_confirmed(&worker));
    assert_eq!(
        describe_projects(&tree_of(&model, &worker), true),
        ProjectsBody::Empty
    );
    assert_eq!(EMPTY_TITLE, "No projects yet");
    assert_eq!(EMPTY_DETAIL, "Add a project to hold sessions");
}

#[test]
fn rows_show_name_folder_and_nested_session_titles_in_order() {
    let (mut model, worker) = model();
    model
        .ingest_projects(
            &worker,
            &projects(&[
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
            ]),
        )
        .expect("valid projects");
    model
        .ingest_workspace(
            &worker,
            &workspace(vec![
                ("s2", PROJECT_A, "Second"),
                ("s1", PROJECT_A, "First"),
            ]),
        )
        .expect("valid workspace");
    let ProjectsBody::Rows(rows) = describe_projects(&tree_of(&model, &worker), true) else {
        panic!("expected rows");
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, PROJECT_A, "case=created-order");
    assert_eq!(rows[0].name, "Alpha");
    assert_eq!(rows[0].folder.as_deref(), Some("/work/alpha"));
    assert!(!rows[0].synthetic);
    let sessions: Vec<(&str, &str)> = rows[0]
        .sessions
        .iter()
        .map(|session| (session.id.as_str(), session.title.as_str()))
        .collect();
    assert_eq!(
        sessions,
        [("s2", "Second"), ("s1", "First")],
        "case=session-order"
    );
    assert_eq!(rows[1].name, "Beta");
    assert_eq!(rows[1].folder.as_deref(), Some("/work/beta"));
}

#[test]
fn synthetic_row_uses_its_opaque_id_and_has_no_folder() {
    let (mut model, worker) = model();
    model
        .ingest_projects(
            &worker,
            &projects(&[(PROJECT_A, project("Alpha", "/work/alpha", 1.0))]),
        )
        .expect("valid projects");
    model
        .ingest_workspace(&worker, &workspace(vec![("s-orphan", UNKNOWN, "Orphan")]))
        .expect("valid workspace");
    let tree = tree_of(&model, &worker);
    assert!(matches!(
        tree.rows().first(),
        Some(ProjectTreeRow::Known(_))
    ));
    let ProjectsBody::Rows(rows) = describe_projects(&tree, true) else {
        panic!("expected rows");
    };
    assert_eq!(rows.len(), 2);
    let synthetic = &rows[1];
    assert!(synthetic.synthetic, "case=synthetic");
    assert_eq!(synthetic.name, UNKNOWN, "case=opaque-id-label");
    assert_eq!(synthetic.folder, None, "case=no-folder");
    assert_eq!(synthetic.sessions[0].title, "Orphan");
}
