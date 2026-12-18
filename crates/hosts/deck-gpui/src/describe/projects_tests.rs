use std::collections::BTreeMap;

use lattice_deck_model::{
    ChromeInput, DeckModel, LinkPath, LinkState, ProjectTree, ProjectTreeRow, SessionCreateFrame,
    ShellInput, WorkerConfig, WorkerId,
};
use lattice_sync_state::{Node, ObjectNode};

use super::*;
use crate::describe::glyph::GlyphShape;
use crate::tokens::state;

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

fn describe(tree: &ProjectTree, confirmed: bool, selected: Option<&str>) -> ProjectsBody {
    let workspace = WorkspaceFrame::default();
    describe_projects(tree, confirmed, selected, &workspace, |_| {
        SessionCreateFrame::default()
    })
}

/// Drives a real model to obtain one pending or failed session-create frame.
fn create_frame(project_id: &str, error: Option<&'static str>) -> SessionCreateFrame {
    let (mut model, worker) = model();
    model
        .ingest_projects(
            &worker,
            &projects(&[(project_id, project("Project", "/work/p", 1.0))]),
        )
        .expect("valid projects");
    model
        .route_input(ShellInput::Chrome(ChromeInput::SubmitSessionCreate {
            worker: worker.clone(),
            project: project_id.to_owned(),
        }))
        .expect("submit routes");
    if let Some(code) = error {
        model.report_session_create_error(&worker, project_id, code);
    }
    model.shell_frame().session_create(project_id)
}

#[test]
fn unconfirmed_replica_hides_the_tree_and_empty_state() {
    let (model, worker) = model();
    assert!(!model.projects_confirmed(&worker));
    assert_eq!(
        describe(&tree_of(&model, &worker), false, None),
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
        describe(&tree_of(&model, &worker), true, None),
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
    let ProjectsBody::Rows(rows) = describe(&tree_of(&model, &worker), true, Some("s2")) else {
        panic!("expected rows");
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, PROJECT_A, "case=created-order");
    assert_eq!(rows[0].name, "Alpha");
    assert_eq!(rows[0].folder.as_deref(), Some("/work/alpha"));
    assert!(!rows[0].synthetic);
    assert!(rows[0].sessions[0].selected, "case=selected-session-flag");
    assert!(!rows[0].sessions[1].selected);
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
    let ProjectsBody::Rows(rows) = describe(&tree, true, None) else {
        panic!("expected rows");
    };
    assert_eq!(rows.len(), 2);
    let synthetic = &rows[1];
    assert!(synthetic.synthetic, "case=synthetic");
    assert_eq!(synthetic.name, UNKNOWN, "case=opaque-id-label");
    assert_eq!(synthetic.folder, None, "case=no-folder");
    assert_eq!(synthetic.sessions[0].title, "Orphan");
}

#[test]
fn session_create_status_describes_waiting_and_failure_rows() {
    assert_eq!(
        session_create_status(&SessionCreateFrame::default()),
        None,
        "case=idle"
    );
    let pending = session_create_status(&create_frame(PROJECT_A, None)).expect("pending status");
    assert_eq!(pending.copy, "creating session…");
    assert!(!pending.failed);
    assert_eq!(pending.glyph.shape, GlyphShape::Bar);
    assert_eq!(pending.glyph.hue, state::WAITING);

    let failed = session_create_status(&create_frame(PROJECT_A, Some("session.bounds_exceeded")))
        .expect("failed status");
    assert_eq!(failed.copy, "failed · session.bounds_exceeded");
    assert!(failed.failed);
    assert_eq!(failed.glyph.shape, GlyphShape::Square);
    assert_eq!(failed.glyph.hue, state::ERROR);
}

#[test]
fn known_project_rows_carry_their_own_session_create_state() {
    let (mut model, worker) = model();
    model
        .ingest_projects(
            &worker,
            &projects(&[
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
            ]),
        )
        .expect("valid projects");
    let tree = tree_of(&model, &worker);
    let pending = create_frame(PROJECT_A, None);
    let failed = create_frame(PROJECT_B, Some("session.offline"));
    let workspace = WorkspaceFrame::default();
    let body = describe_projects(&tree, true, None, &workspace, |project_id| {
        if project_id == PROJECT_A {
            pending.clone()
        } else {
            failed.clone()
        }
    });
    let ProjectsBody::Rows(rows) = body else {
        panic!("expected rows");
    };
    assert!(rows[0].session_create.pending(), "case=a:pending");
    assert_eq!(rows[0].session_create.code(), None, "case=a:no-code");
    assert!(!rows[1].session_create.pending(), "case=b:not-pending");
    assert_eq!(
        rows[1].session_create.code(),
        Some("session.offline"),
        "case=b:code"
    );
}
