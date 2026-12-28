//! Unit tests for device-local rename prompts, destructive confirmation
//! dialogs, and removal reconciliation (`07-projects-actions.md` PSA-1..PSA-17,
//! `01-workspace.md` WS-55..WS-58, `07-projects.md` PS-55).

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::InstanceId;

use crate::{
    ChromeInput, DeckInputError, DeckModel, DestructiveConfirmDialogFrame, DestructiveConfirmFrame,
    DestructiveTarget, InputRoute, LinkPath, LinkState, RenameDialogFrame, RenameFrame,
    RenameTarget, ShellInput, WorkerConfig, WorkerId,
};

const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const UNKNOWN_P: &str = "dddddddddddddddddddddddddddddddd";
const IID_1: &str = "0123456789abcdef0123456789abcdef";
const IID_2: &str = "fedcba9876543210fedcba9876543210";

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

fn placement(id: &str, instance: &str) -> Node {
    object(
        "placement",
        &[
            ("id", Node::string(id)),
            ("instance", Node::string(instance)),
            ("surface", Node::string("main")),
        ],
    )
}

fn tab(id: &str, title: &str, placements: Vec<Node>) -> Node {
    object(
        "tab",
        &[
            ("id", Node::string(id)),
            ("title", Node::string(title)),
            ("placements", Node::List(placements)),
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

fn directory(ids: &[&str]) -> Node {
    let entries = ids
        .iter()
        .map(|id| {
            let record = object(
                "instance",
                &[
                    ("app", Node::string("demo")),
                    ("package", Node::string("pkg")),
                    ("mode", Node::string("pane")),
                    ("phase", Node::string("running")),
                    ("params", Node::string("")),
                    ("extension_points", Node::List(vec![])),
                ],
            );
            ((*id).to_owned(), record)
        })
        .collect::<BTreeMap<_, _>>();
    Node::Map(entries)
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

fn chrome(input: ChromeInput) -> ShellInput {
    ShellInput::Chrome(input)
}

fn seeded_model() -> (DeckModel, WorkerId) {
    let w = worker("worker-a");
    let mut model = DeckModel::default();
    model.upsert_worker(WorkerConfig::new(w.clone(), "build-01", direct()));
    model
        .ingest_directory(&w, &directory(&[IID_1, IID_2]))
        .expect("valid directory");
    model
        .ingest_projects(
            &w,
            &projects(&[
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
            ]),
        )
        .expect("valid projects");
    model
        .ingest_workspace(
            &w,
            &workspace(vec![
                session(
                    "s1",
                    PROJECT_A,
                    "Build",
                    vec![
                        tab("t1", "Main", vec![placement("p1", IID_1)]),
                        tab("t2", "Logs", vec![placement("p2", IID_2)]),
                    ],
                ),
                session("s2", UNKNOWN_P, "Orphan", vec![tab("t3", "Shell", vec![])]),
            ]),
        )
        .expect("valid workspace");
    (model, w)
}

fn rename_dialog(model: &DeckModel) -> RenameDialogFrame {
    match model.shell_frame().rename() {
        RenameFrame::Dialog(dialog) => dialog.clone(),
        RenameFrame::Closed => panic!("expected open rename dialog"),
    }
}

fn confirm_dialog(model: &DeckModel) -> DestructiveConfirmDialogFrame {
    match model.shell_frame().destructive_confirm() {
        DestructiveConfirmFrame::Dialog(dialog) => dialog.clone(),
        DestructiveConfirmFrame::Closed => panic!("expected open destructive confirmation"),
    }
}

#[test]
fn open_rename_and_confirm_validate_confirmed_targets() {
    let (mut model, _) = seeded_model();
    model
        .route_input(chrome(ChromeInput::OpenRename(RenameTarget::Project {
            id: PROJECT_A.to_owned(),
        })))
        .expect("known project rename opens");
    let dialog = rename_dialog(&model);
    assert_eq!(dialog.initial_name(), "Alpha", "case=project-prefill");
    assert_eq!(dialog.target().id(), PROJECT_A, "case=project-id");
    assert!(!dialog.pending());
    assert_eq!(dialog.error(), None);

    model
        .route_input(chrome(ChromeInput::OpenRename(RenameTarget::Session {
            id: "s1".to_owned(),
        })))
        .expect("session rename opens");
    assert_eq!(rename_dialog(&model).initial_name(), "Build");

    model
        .route_input(chrome(ChromeInput::OpenRename(RenameTarget::Tab {
            id: "t2".to_owned(),
        })))
        .expect("tab rename opens");
    assert_eq!(rename_dialog(&model).initial_name(), "Logs");

    model
        .route_input(chrome(ChromeInput::OpenDestructiveConfirm(
            DestructiveTarget::Project {
                id: PROJECT_B.to_owned(),
            },
        )))
        .expect("known project delete opens");
    let confirm = confirm_dialog(&model);
    assert_eq!(confirm.target_label(), "Beta");
    assert_eq!(confirm.target().id(), PROJECT_B);
}

#[test]
fn open_rename_and_confirm_refuse_synthetic_and_absent_targets() {
    let (mut model, _) = seeded_model();
    for input in [
        ChromeInput::OpenRename(RenameTarget::Project {
            id: UNKNOWN_P.to_owned(),
        }),
        ChromeInput::OpenDestructiveConfirm(DestructiveTarget::Project {
            id: UNKNOWN_P.to_owned(),
        }),
        ChromeInput::OpenRename(RenameTarget::Session {
            id: "absent".to_owned(),
        }),
        ChromeInput::OpenDestructiveConfirm(DestructiveTarget::Tab {
            id: "absent".to_owned(),
        }),
    ] {
        let error = model
            .route_input(chrome(input.clone()))
            .expect_err("absent or synthetic target is refused");
        assert_eq!(error, DeckInputError::UnknownChromeTarget, "case={input:?}");
    }
}

#[test]
fn rename_submit_blocks_duplicates_and_keeps_error_until_reopen() {
    let (mut model, w) = seeded_model();
    let target = RenameTarget::Project {
        id: PROJECT_A.to_owned(),
    };
    model
        .route_input(chrome(ChromeInput::OpenRename(target.clone())))
        .expect("open");
    let before = model.shell_frame().projects().clone();
    let routed = model
        .route_input(chrome(ChromeInput::SubmitRename {
            name: "Renamed Alpha".to_owned(),
        }))
        .expect("submit routes");
    assert!(matches!(routed, InputRoute::Chrome(_)));
    assert!(rename_dialog(&model).pending());
    assert_eq!(model.shell_frame().projects(), &before);
    assert_eq!(
        model
            .route_input(chrome(ChromeInput::SubmitRename {
                name: "Again".to_owned(),
            }))
            .expect_err("duplicate refused"),
        DeckInputError::Busy
    );
    model.report_rename_error(&w, &target, "project.duplicate_name");
    let errored = rename_dialog(&model);
    assert!(!errored.pending());
    assert_eq!(errored.error(), Some("project.duplicate_name"));
    model
        .route_input(chrome(ChromeInput::CloseRename))
        .expect("close");
    model
        .route_input(chrome(ChromeInput::OpenRename(target)))
        .expect("reopen");
    assert_eq!(rename_dialog(&model).error(), None);
}

#[test]
fn rename_ok_closes_prompt_without_optimistic_label_mutation() {
    let (mut model, w) = seeded_model();
    let target = RenameTarget::Project {
        id: PROJECT_A.to_owned(),
    };
    let before = model.shell_frame().projects().clone();
    model
        .route_input(chrome(ChromeInput::OpenRename(target.clone())))
        .expect("open");
    model
        .route_input(chrome(ChromeInput::SubmitRename {
            name: "Renamed Alpha".to_owned(),
        }))
        .expect("submit");
    model.report_rename_succeeded(&w, &target);
    assert_eq!(*model.shell_frame().rename(), RenameFrame::Closed);
    assert_eq!(
        model.shell_frame().projects(),
        &before,
        "case=labels-wait-for-confirmed-sync"
    );
    model
        .ingest_projects(
            &w,
            &projects(&[
                (PROJECT_A, project("Renamed Alpha", "/work/alpha", 1.0)),
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
            ]),
        )
        .expect("confirmed rename");
    let frame = model.shell_frame();
    let crate::ProjectTreeRow::Known(row) = &frame.projects().rows()[0] else {
        panic!("expected known row");
    };
    assert_eq!(row.name(), "Renamed Alpha", "case=confirmed-name");
}

#[test]
fn rename_offline_submissions_keep_dialog_with_domain_offline_code() {
    for (target, want_code) in [
        (
            RenameTarget::Project {
                id: PROJECT_A.to_owned(),
            },
            "project.offline",
        ),
        (
            RenameTarget::Session {
                id: "s1".to_owned(),
            },
            "session.offline",
        ),
        (
            RenameTarget::Tab {
                id: "t1".to_owned(),
            },
            "tab.offline",
        ),
    ] {
        let (mut model, w) = seeded_model();
        model
            .set_link(&w, LinkState::Offline { code: "down" })
            .expect("offline");
        model
            .route_input(chrome(ChromeInput::OpenRename(target)))
            .expect("open offline");
        let err = model
            .route_input(chrome(ChromeInput::SubmitRename {
                name: "Next".to_owned(),
            }))
            .expect_err("offline refused");
        assert_eq!(err, DeckInputError::LinkUnusable, "case={want_code}");
        let dialog = rename_dialog(&model);
        assert_eq!(dialog.error(), Some(want_code));
        assert!(!dialog.pending());
    }
}

#[test]
fn confirm_offline_submissions_keep_dialog_with_domain_offline_code() {
    for (target, want_code) in [
        (
            DestructiveTarget::Project {
                id: PROJECT_A.to_owned(),
            },
            "project.offline",
        ),
        (
            DestructiveTarget::Session {
                id: "s1".to_owned(),
            },
            "session.offline",
        ),
        (
            DestructiveTarget::Tab {
                id: "t1".to_owned(),
            },
            "tab.offline",
        ),
    ] {
        let (mut model, w) = seeded_model();
        model.set_link(&w, LinkState::Connecting).expect("offline");
        model
            .route_input(chrome(ChromeInput::OpenDestructiveConfirm(target)))
            .expect("open offline");
        let err = model
            .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
            .expect_err("offline refused");
        assert_eq!(err, DeckInputError::LinkUnusable, "case={want_code}");
        let dialog = confirm_dialog(&model);
        assert_eq!(dialog.error(), Some(want_code));
        assert!(!dialog.pending());
    }
}

#[test]
fn destructive_confirm_keeps_errors_and_reopen_clears_error() {
    let (mut model, w) = seeded_model();
    let target = DestructiveTarget::Project {
        id: PROJECT_A.to_owned(),
    };
    model
        .route_input(chrome(ChromeInput::OpenDestructiveConfirm(target.clone())))
        .expect("open");
    model
        .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
        .expect("confirm");
    assert!(confirm_dialog(&model).pending());
    assert_eq!(
        model
            .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
            .expect_err("duplicate"),
        DeckInputError::Busy
    );
    model.report_destructive_error(&w, &target, "project.has_sessions");
    let errored = confirm_dialog(&model);
    assert!(!errored.pending());
    assert_eq!(errored.error(), Some("project.has_sessions"));
    model
        .route_input(chrome(ChromeInput::CloseDestructiveConfirm))
        .expect("close");
    model
        .route_input(chrome(ChromeInput::OpenDestructiveConfirm(target)))
        .expect("reopen");
    assert_eq!(confirm_dialog(&model).error(), None);
}

#[test]
fn destructive_confirm_closes_only_on_confirmed_sync_removal() {
    let (mut model, w) = seeded_model();
    let target = DestructiveTarget::Project {
        id: PROJECT_A.to_owned(),
    };
    model
        .route_input(chrome(ChromeInput::OpenDestructiveConfirm(target.clone())))
        .expect("open");
    model
        .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
        .expect("confirm");
    model.report_destructive_succeeded(&w, &target);
    assert!(
        confirm_dialog(&model).pending(),
        "case=stays-pending-until-confirmed-sync-removal"
    );
    model
        .ingest_projects(
            &w,
            &projects(&[(PROJECT_B, project("Beta", "/work/beta", 2.0))]),
        )
        .expect("remove project A");
    assert_eq!(
        *model.shell_frame().destructive_confirm(),
        DestructiveConfirmFrame::Closed
    );
    model
        .ingest_projects(
            &w,
            &projects(&[
                (PROJECT_A, project("Alpha", "/work/alpha", 1.0)),
                (PROJECT_B, project("Beta", "/work/beta", 2.0)),
            ]),
        )
        .expect("re-add");
    model
        .route_input(chrome(ChromeInput::OpenDestructiveConfirm(target)))
        .expect("reopen");
    assert!(!confirm_dialog(&model).pending(), "case=pending-cleared");
}

#[test]
fn confirmed_tab_close_reconciles_active_tab_and_focus() {
    let (mut model, w) = seeded_model();
    model
        .route_input(chrome(ChromeInput::SelectTab {
            worker: w.clone(),
            tab_id: "t2".to_owned(),
        }))
        .expect("select t2");
    model
        .route_input(chrome(ChromeInput::FocusPlacement {
            placement_id: "p2".to_owned(),
        }))
        .expect("focus p2");
    model
        .route_input(chrome(ChromeInput::OpenDestructiveConfirm(
            DestructiveTarget::Tab {
                id: "t2".to_owned(),
            },
        )))
        .expect("open");
    model
        .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
        .expect("confirm");
    model
        .ingest_workspace(
            &w,
            &workspace(vec![
                session(
                    "s1",
                    PROJECT_A,
                    "Build",
                    vec![tab("t1", "Main", vec![placement("p1", IID_1)])],
                ),
                session("s2", UNKNOWN_P, "Orphan", vec![tab("t3", "Shell", vec![])]),
            ]),
        )
        .expect("t2 removed");
    assert_eq!(
        *model.shell_frame().destructive_confirm(),
        DestructiveConfirmFrame::Closed
    );
    let frame = model.shell_frame();
    assert_eq!(
        frame.workspace().selected_session().map(|s| s.id()),
        Some("s1")
    );
    assert_eq!(frame.workspace().active_tab().map(|t| t.id()), Some("t1"));
    // FU-21: focus moves to the visible tab's first placement.
    assert_eq!(
        model
            .render_scope(&w, &InstanceId::new(IID_1).expect("iid"))
            .expect("scope")
            .focused_instance(),
        Some(&InstanceId::new(IID_1).expect("iid"))
    );
}

#[test]
fn confirmed_session_kill_reconciles_selection_and_focus() {
    let (mut model, w) = seeded_model();
    model
        .route_input(chrome(ChromeInput::FocusPlacement {
            placement_id: "p1".to_owned(),
        }))
        .expect("focus p1");
    model
        .ingest_workspace(
            &w,
            &workspace(vec![session(
                "s2",
                UNKNOWN_P,
                "Orphan",
                vec![tab("t3", "Shell", vec![])],
            )]),
        )
        .expect("s1 killed");
    let frame = model.shell_frame();
    assert_eq!(
        frame.workspace().selected_session().map(|s| s.id()),
        Some("s2")
    );
    assert_eq!(frame.workspace().active_tab().map(|t| t.id()), Some("t3"));
    assert_eq!(
        model
            .render_scope(&w, &InstanceId::new(IID_1).expect("iid"))
            .expect("scope")
            .focused_instance(),
        None
    );
}

// PSA-13, PSA-15, PSA-16: force kill has pending, error, and success states.
#[test]
fn ws60_tab_kill_confirmation_tracks_pending_error_and_removal() {
    let (mut model, w) = seeded_model();
    let target = DestructiveTarget::TabKill {
        id: "t2".to_owned(),
    };
    let open = ChromeInput::OpenDestructiveConfirm(target.clone());
    model.route_input(chrome(open)).expect("open");
    assert_eq!(confirm_dialog(&model).target_label(), "Logs");
    model
        .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
        .expect("submit");
    assert!(confirm_dialog(&model).pending(), "case=pending");
    assert_eq!(
        model.route_input(chrome(ChromeInput::SubmitDestructiveConfirm)),
        Err(DeckInputError::Busy),
        "case=duplicate"
    );
    model.report_destructive_error(&w, &target, "tab.outcome_unknown");
    let failed = confirm_dialog(&model);
    assert!(!failed.pending(), "case=settled");
    assert_eq!(failed.error(), Some("tab.outcome_unknown"));
    model
        .route_input(chrome(ChromeInput::SubmitDestructiveConfirm))
        .expect("retry");
    model.report_destructive_succeeded(&w, &target);
    assert!(confirm_dialog(&model).pending(), "case=awaits-sync");
    let remaining = vec![tab("t1", "Main", vec![placement("p1", IID_1)])];
    model
        .ingest_workspace(
            &w,
            &workspace(vec![session("s1", PROJECT_A, "Build", remaining)]),
        )
        .expect("t2 removed");
    assert_eq!(
        *model.shell_frame().destructive_confirm(),
        DestructiveConfirmFrame::Closed
    );
}
