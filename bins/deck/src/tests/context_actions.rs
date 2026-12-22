//! Host tests for project/session/tab rename, kill, close, and remove RPCs
//! (`07-projects-actions.md` PSA-1..PSA-17, `01-workspace.md` WS-55..WS-58).

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;

use gpui::{Entity, VisualTestContext};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    ChromeInput, DestructiveConfirmFrame, DestructiveTarget, LinkState, ProjectTreeRow,
    RenameFrame, RenameTarget, ShellFrame,
};
use lattice_link_contract::{NodeId, PeerState};
use lattice_node::PeerStatus;
use lattice_reliable_memory::{MemoryConn, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{
    METHOD_PROJECT_REMOVE, METHOD_PROJECT_RENAME, METHOD_SESSION_KILL, METHOD_SESSION_RENAME,
    METHOD_TAB_CLOSE, METHOD_TAB_KILL, METHOD_TAB_RENAME, ProjectError, ProjectRemoveRequest,
    ProjectRemoveResponse, ProjectRenameRequest, ProjectRenameResponse, SessionKillRequest,
    SessionKillResponse, SessionRenameRequest, SessionRenameResponse, TabCloseRequest,
    TabCloseResponse, TabKillRequest, TabKillResponse, TabRenameRequest, TabRenameResponse,
    WorkspaceError, encode_canonical,
};
use tokio::sync::watch;

use super::{
    MAX_ROUNDS, ROUND_SLEEP, TestIo, chrome, connect, memory_uplink_for, open, peer, pinned, send,
    shown, test_host, wait, worker_of,
};
use crate::fixtures::FIXTURE_PROJECT;
use crate::host::DeckHost;
use crate::link::Connection;

const LOG_CAPACITY: usize = 16;
const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

type CallLog = Receiver<(String, Vec<u8>)>;

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

fn projects_node(records: &[(&str, &str, &str, f64)]) -> Node {
    let entries = records
        .iter()
        .map(|(id, name, folder, created)| {
            let record = object(
                "project",
                &[
                    ("name", Node::string(name)),
                    ("folder", Node::string(folder)),
                    ("created", Node::number(*created).expect("ordinal")),
                ],
            );
            ((*id).to_owned(), record)
        })
        .collect::<BTreeMap<_, _>>();
    Node::Map(entries)
}

fn workspace_node(sessions: Vec<Node>) -> Node {
    object("workspace", &[("sessions", Node::List(sessions))])
}

fn session_node(id: &str, project: &str, title: &str, tabs: Vec<Node>) -> Node {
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

fn tab_node(id: &str, title: &str) -> Node {
    object(
        "tab",
        &[
            ("id", Node::string(id)),
            ("title", Node::string(title)),
            ("placements", Node::List(Vec::new())),
        ],
    )
}

fn spawn_scripted_with<F>(register: F) -> (RpcConn<MemoryConn>, Receiver<(String, Vec<u8>)>)
where
    F: FnOnce(&mut MethodRouter<MemorySendStream>, SyncSender<(String, Vec<u8>)>) + Send + 'static,
{
    let (deck, worker) = conn_pair(peer(71), peer(72)).expect("memory pair");
    let (log_tx, log_rx) = sync_channel(LOG_CAPACITY);
    thread::Builder::new()
        .name("scripted-context-worker".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("test runtime builds");
            runtime.block_on(async move {
                let mut methods = MethodRouter::new();
                register(&mut methods, log_tx);
                let rpc = RpcConn::new(worker);
                while let Ok(incoming) = rpc.accept().await {
                    match incoming {
                        Incoming::Channel(channel) => drop(channel),
                        Incoming::Call(call) => drop(methods.dispatch(call).await),
                    }
                }
            });
        })
        .expect("scripted worker thread starts");
    (RpcConn::new(deck), log_rx)
}

fn host_with_seeded_state(
    worker_peer: NodeId,
    rpc: RpcConn<MemoryConn>,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    lattice_deck_model::WorkerId,
) {
    let uplink = memory_uplink_for(worker_peer, rpc);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(worker_peer, "build-01")], None);
    let (host, mut cx) = open(deck);
    wait(
        "connected",
        || shown(&host, &mut cx),
        |frame| matches!(frame.title_bar().link(), Some(LinkState::Connected { .. })),
    );
    let worker = worker_of(worker_peer);
    host.update(&mut cx, |host, _| {
        host.test_ingest_projects(
            &worker,
            &projects_node(&[(PROJECT_A, "Alpha", "/work/alpha", 1.0)]),
        );
        host.test_ingest_workspace(
            &worker,
            &workspace_node(vec![session_node(
                "s1",
                PROJECT_A,
                "Build",
                vec![tab_node("t1", "Logs")],
            )]),
        );
    });
    (host, cx, worker)
}

fn wait_log(log: &Receiver<(String, Vec<u8>)>) -> (String, Vec<u8>) {
    for _ in 0..MAX_ROUNDS {
        match log.try_recv() {
            Ok(entry) => return entry,
            Err(TryRecvError::Empty) => thread::sleep(ROUND_SLEEP),
            Err(TryRecvError::Disconnected) => panic!("worker log closed before a call"),
        }
    }
    panic!("case=request timed out");
}

fn rename_error(frame: &ShellFrame) -> Option<&'static str> {
    match frame.rename() {
        RenameFrame::Dialog(dialog) => dialog.error(),
        RenameFrame::Closed => None,
    }
}

fn confirm_error(frame: &ShellFrame) -> Option<&'static str> {
    match frame.destructive_confirm() {
        DestructiveConfirmFrame::Dialog(dialog) => dialog.error(),
        DestructiveConfirmFrame::Closed => None,
    }
}

fn submit_rename(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    target: RenameTarget,
    name: &str,
) -> (Delivery, ShellFrame) {
    let (open_delivery, _) = send(host, cx, chrome(ChromeInput::OpenRename(target)));
    assert_eq!(open_delivery, Delivery::Accepted, "case=open-rename");
    send(
        host,
        cx,
        chrome(ChromeInput::SubmitRename {
            name: name.to_owned(),
        }),
    )
}

fn submit_confirm(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    target: DestructiveTarget,
) -> (Delivery, ShellFrame) {
    let (open_delivery, _) = send(
        host,
        cx,
        chrome(ChromeInput::OpenDestructiveConfirm(target)),
    );
    assert_eq!(open_delivery, Delivery::Accepted, "case=open-confirm");
    send(host, cx, chrome(ChromeInput::SubmitDestructiveConfirm))
}

#[test]
fn project_rename_sends_typed_request_and_keeps_label_until_confirmed_sync() {
    let (rpc, log) = spawn_scripted_with(|methods, log_tx| {
        methods.register_unary_typed::<ProjectRenameRequest, ProjectRenameResponse, _, _>(
            METHOD_PROJECT_RENAME,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_PROJECT_RENAME.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    if request.name == "Dup" {
                        Ok(ProjectRenameResponse::Error(ProjectError::DuplicateName))
                    } else {
                        Ok(ProjectRenameResponse::Ok)
                    }
                }
            },
        );
    });
    let (host, mut cx, worker) = host_with_seeded_state(peer(80), rpc);
    let target = RenameTarget::Project {
        id: PROJECT_A.to_owned(),
    };
    assert_eq!(
        submit_rename(&host, &mut cx, target, "Dup").0,
        Delivery::Accepted
    );
    assert!(host.read_with(&cx, |h, _| h.has_project_action(&worker)));
    let frame = wait(
        "dup",
        || shown(&host, &mut cx),
        |f| rename_error(f).is_some(),
    );
    assert_eq!(rename_error(&frame), Some("project.duplicate_name"));
    let _ = wait_log(&log);

    send(
        &host,
        &mut cx,
        chrome(ChromeInput::SubmitRename {
            name: "Next".to_owned(),
        }),
    );
    let frame = wait(
        "ok",
        || shown(&host, &mut cx),
        |f| *f.rename() == RenameFrame::Closed,
    );
    let ProjectTreeRow::Known(row) = &frame.projects().rows()[0] else {
        panic!("expected known project");
    };
    assert_eq!(row.name(), "Alpha", "case=waits-for-confirmed-projects");
    let _ = wait_log(&log);
}

#[test]
fn project_remove_maps_has_sessions_and_sends_typed_request() {
    let (rpc, log) = spawn_scripted_with(|methods, log_tx| {
        methods.register_unary_typed::<ProjectRemoveRequest, ProjectRemoveResponse, _, _>(
            METHOD_PROJECT_REMOVE,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_PROJECT_REMOVE.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    Ok(ProjectRemoveResponse::Error(ProjectError::HasSessions))
                }
            },
        );
    });
    let (host, mut cx, _worker) = host_with_seeded_state(peer(83), rpc);
    let (delivery, _) = submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Project {
            id: PROJECT_A.to_owned(),
        },
    );
    assert_eq!(delivery, Delivery::Accepted);
    let frame = wait(
        "has-sessions",
        || shown(&host, &mut cx),
        |f| confirm_error(f).is_some(),
    );
    assert_eq!(confirm_error(&frame), Some("project.has_sessions"));
    assert_eq!(
        wait_log(&log),
        (
            METHOD_PROJECT_REMOVE.to_owned(),
            encode_canonical(&ProjectRemoveRequest {
                project: PROJECT_A.to_owned(),
            }),
        )
    );
}

#[test]
fn workspace_rename_maps_psa_17_codes() {
    let (rpc, log) = spawn_scripted_with(|methods, log_tx| {
        let log_sr = log_tx.clone();
        methods.register_unary_typed::<SessionRenameRequest, SessionRenameResponse, _, _>(
            METHOD_SESSION_RENAME,
            move |request| {
                let log_tx = log_sr.clone();
                async move {
                    log_tx
                        .try_send((METHOD_SESSION_RENAME.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    Ok(SessionRenameResponse::Error(WorkspaceError::UnknownSession))
                }
            },
        );
        methods.register_unary_typed::<TabRenameRequest, TabRenameResponse, _, _>(
            METHOD_TAB_RENAME,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_TAB_RENAME.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    Ok(TabRenameResponse::Error(WorkspaceError::BoundsExceeded))
                }
            },
        );
    });
    let (host, mut cx, _worker) = host_with_seeded_state(peer(81), rpc);

    submit_rename(
        &host,
        &mut cx,
        RenameTarget::Session {
            id: "s1".to_owned(),
        },
        "Next",
    );
    let frame = wait(
        "s-unk",
        || shown(&host, &mut cx),
        |f| rename_error(f).is_some(),
    );
    assert_eq!(rename_error(&frame), Some("session.unknown_session"));
    let _ = wait_log(&log);

    submit_rename(
        &host,
        &mut cx,
        RenameTarget::Tab {
            id: "t1".to_owned(),
        },
        "Long",
    );
    let frame = wait(
        "t-bnds",
        || shown(&host, &mut cx),
        |f| rename_error(f).is_some(),
    );
    assert_eq!(rename_error(&frame), Some("tab.bounds_exceeded"));
    let _ = wait_log(&log);
}

#[test]
fn tab_close_reset_maps_outcome_unknown() {
    let (rpc, log) = spawn_scripted_with(|methods, log_tx| {
        methods.register_unary_typed::<TabCloseRequest, TabCloseResponse, _, _>(
            METHOD_TAB_CLOSE,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_TAB_CLOSE.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    Err(RpcError::UnknownMethod(METHOD_TAB_CLOSE.to_owned()))
                }
            },
        );
    });
    let (host, mut cx, _worker) = host_with_seeded_state(peer(85), rpc);
    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Tab {
            id: "t1".to_owned(),
        },
    );
    let frame = wait(
        "t-rst",
        || shown(&host, &mut cx),
        |f| confirm_error(f).is_some(),
    );
    assert_eq!(confirm_error(&frame), Some("tab.outcome_unknown"));
    let _ = wait_log(&log);
}

// PSA-13: confirming a force kill sends exactly one `workspace.tab.kill`.
#[test]
fn tab_kill_sends_one_call_and_reports_the_rejection() {
    let (rpc, log) = spawn_scripted_with(|methods, log_tx| {
        methods.register_unary_typed::<TabKillRequest, TabKillResponse, _, _>(
            METHOD_TAB_KILL,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_TAB_KILL.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    Ok(TabKillResponse::Error(WorkspaceError::UnknownTab))
                }
            },
        );
    });
    let (host, mut cx, _worker) = host_with_seeded_state(peer(86), rpc);
    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::TabKill {
            id: "t1".to_owned(),
        },
    );
    let frame = wait(
        "t-kill",
        || shown(&host, &mut cx),
        |f| confirm_error(f).is_some(),
    );
    assert_eq!(confirm_error(&frame), Some("tab.unknown_tab"));
    let (method, payload) = wait_log(&log);
    assert_eq!(method, METHOD_TAB_KILL);
    let want = encode_canonical(&TabKillRequest {
        tab: "t1".to_owned(),
    });
    assert_eq!(payload, want);
    assert!(log.try_recv().is_err(), "case=exactly-one-call");
}

#[test]
fn session_kill_waits_for_confirmed_workspace_removal() {
    let (rpc, log) = spawn_scripted_with(|methods, log_tx| {
        methods.register_unary_typed::<SessionKillRequest, SessionKillResponse, _, _>(
            METHOD_SESSION_KILL,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_SESSION_KILL.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    Ok(SessionKillResponse::Ok)
                }
            },
        );
    });
    let (host, mut cx, worker) = host_with_seeded_state(peer(84), rpc);
    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Session {
            id: "s1".to_owned(),
        },
    );
    assert!(host.read_with(&cx, |h, _| h.has_workspace_action(&worker)));
    cx.run_until_parked();
    assert_eq!(
        wait_log(&log),
        (
            METHOD_SESSION_KILL.to_owned(),
            encode_canonical(&SessionKillRequest {
                session: "s1".to_owned(),
            }),
        )
    );
    host.update(&mut cx, |host, _| {
        host.test_ingest_workspace(&worker, &workspace_node(Vec::new()));
    });
    let frame = shown(&host, &mut cx);
    assert_eq!(
        *frame.destructive_confirm(),
        DestructiveConfirmFrame::Closed
    );
}

fn spawn_gated_session_rename() -> (RpcConn<MemoryConn>, CallLog, watch::Sender<bool>) {
    let (release_tx, release_rx) = watch::channel(false);
    let (rpc, log) = spawn_scripted_with(move |methods, log_tx| {
        methods.register_unary_typed::<SessionRenameRequest, SessionRenameResponse, _, _>(
            METHOD_SESSION_RENAME,
            move |request| {
                let log_tx = log_tx.clone();
                let mut release = release_rx.clone();
                async move {
                    log_tx
                        .try_send((METHOD_SESSION_RENAME.to_owned(), encode_canonical(&request)))
                        .expect("log");
                    drop(release.wait_for(|open| *open).await);
                    Err(RpcError::UnknownMethod(METHOD_SESSION_RENAME.to_owned()))
                }
            },
        );
    });
    (rpc, log, release_tx)
}

#[test]
fn connection_loss_and_offline_fail_context_actions_conservatively() {
    let (rpc, log, release_tx) = spawn_gated_session_rename();
    let worker_peer = peer(82);
    let (host, mut cx, _worker) = host_with_seeded_state(worker_peer, rpc);
    let (delivery, _) = submit_rename(
        &host,
        &mut cx,
        RenameTarget::Session {
            id: "s1".to_owned(),
        },
        "Held",
    );
    assert_eq!(delivery, Delivery::Accepted);
    cx.run_until_parked();
    let _ = wait_log(&log);

    host.update(&mut cx, |host, cx| {
        host.set_status(
            worker_peer,
            Some(PeerStatus {
                state: Some(PeerState::Lost),
                path: None,
                rtt: None,
            }),
            cx,
        );
    });
    assert_eq!(
        rename_error(&shown(&host, &mut cx)),
        Some("session.outcome_unknown")
    );
    let (delivery, frame) = send(
        &host,
        &mut cx,
        chrome(ChromeInput::SubmitRename {
            name: "Retry".to_owned(),
        }),
    );
    assert_eq!(delivery, Delivery::Refused);
    assert_eq!(rename_error(&frame), Some("session.offline"));

    host.update(&mut cx, |host, cx| {
        host.set_connection(
            worker_peer,
            Connection::Closed {
                code: "reliable.closed",
            },
            cx,
        );
    });
    release_tx.send(true).expect("release");
}

fn open_demo_ready() -> (Entity<DeckHost<MemoryConn>>, VisualTestContext) {
    let (deck, _probe) = connect();
    let (host, mut cx) = open(deck);
    wait(
        "initial-demo",
        || shown(&host, &mut cx),
        |frame| {
            frame.projects_confirmed()
                && frame
                    .workspace()
                    .active_tab()
                    .is_some_and(|t| t.id() == "tab-1")
        },
    );
    (host, cx)
}

#[test]
fn demo_worker_roundtrips_rename_commands() {
    let (host, mut cx) = open_demo_ready();
    submit_rename(
        &host,
        &mut cx,
        RenameTarget::Tab {
            id: "tab-1".to_owned(),
        },
        "New Tab",
    );
    wait(
        "tab-renamed",
        || shown(&host, &mut cx),
        |f| {
            *f.rename() == RenameFrame::Closed
                && f.workspace()
                    .active_tab()
                    .is_some_and(|t| t.title() == "New Tab")
        },
    );
    submit_rename(
        &host,
        &mut cx,
        RenameTarget::Session {
            id: "session-1".to_owned(),
        },
        "New Session",
    );
    wait(
        "session-renamed",
        || shown(&host, &mut cx),
        |f| {
            *f.rename() == RenameFrame::Closed
                && f.workspace()
                    .selected_session()
                    .is_some_and(|s| s.title() == "New Session")
        },
    );
    submit_rename(
        &host,
        &mut cx,
        RenameTarget::Project {
            id: FIXTURE_PROJECT.to_owned(),
        },
        "New Project",
    );
    wait(
        "project-renamed",
        || shown(&host, &mut cx),
        |f| {
            *f.rename() == RenameFrame::Closed
                && matches!(
                    f.projects().rows().first(),
                    Some(ProjectTreeRow::Known(r)) if r.name() == "New Project"
                )
        },
    );
}

#[test]
fn demo_worker_roundtrips_tab_close_session_kill_and_project_remove() {
    let (host, mut cx) = open_demo_ready();
    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Project {
            id: FIXTURE_PROJECT.to_owned(),
        },
    );
    let frame = wait(
        "has-sessions",
        || shown(&host, &mut cx),
        |f| confirm_error(f).is_some(),
    );
    assert_eq!(confirm_error(&frame), Some("project.has_sessions"));
    send(&host, &mut cx, chrome(ChromeInput::CloseDestructiveConfirm));

    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Tab {
            id: "tab-1".to_owned(),
        },
    );
    wait(
        "tab-closed",
        || shown(&host, &mut cx),
        |f| {
            *f.destructive_confirm() == DestructiveConfirmFrame::Closed
                && f.workspace().active_tab().is_none()
        },
    );
    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Session {
            id: "session-1".to_owned(),
        },
    );
    wait(
        "session-killed",
        || shown(&host, &mut cx),
        |f| {
            *f.destructive_confirm() == DestructiveConfirmFrame::Closed
                && f.workspace().sessions().is_empty()
        },
    );
    submit_confirm(
        &host,
        &mut cx,
        DestructiveTarget::Project {
            id: FIXTURE_PROJECT.to_owned(),
        },
    );
    wait(
        "project-removed",
        || shown(&host, &mut cx),
        |f| *f.destructive_confirm() == DestructiveConfirmFrame::Closed && f.projects().is_empty(),
    );
}
