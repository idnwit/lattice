//! Host session-create and selection tests: typed `workspace.session.create`
//! over the real `PlatformRpc` path, outcome mapping, offline refusal, rebind,
//! connection/core loss, selection inputs, and the confirmed demo worker row.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;

use gpui::{Entity, VisualTestContext};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{ChromeInput, LinkState, ProjectTreeRow, SessionCreateFrame, ShellFrame};
use lattice_link_contract::{NodeId, PeerState};
use lattice_node::PeerStatus;
use lattice_reliable_memory::{MemoryConn, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{
    METHOD_SESSION_CREATE, SessionCreateRequest, SessionCreateResponse, WorkspaceError,
};
use tokio::sync::watch;

use super::{
    MAX_ROUNDS, ROUND_SLEEP, TestIo, chrome, connect, memory_uplink_for, open, peer, pinned, send,
    shown, test_host, wait, worker_of,
};
use crate::demo_worker::WORKER_NODE;
use crate::fixtures::FIXTURE_PROJECT;
use crate::host::DeckHost;
use crate::link::Connection;

const LOG_CAPACITY: usize = 8;
const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Scripted answer of one test worker for `workspace.session.create`.
#[derive(Clone)]
pub(super) enum Plan {
    Respond(SessionCreateResponse),
    Gated {
        response: SessionCreateResponse,
        release: watch::Receiver<bool>,
    },
    Reset,
    Silent {
        release: watch::Receiver<bool>,
    },
}

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

pub(super) fn projects_node(records: &[(&str, &str, &str, f64)]) -> Node {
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

fn workspace_node(sessions: Vec<Node>) -> Node {
    object("workspace", &[("sessions", Node::List(sessions))])
}

fn spawn_scripted_with<F>(register: F) -> (RpcConn<MemoryConn>, Receiver<(String, String)>)
where
    F: FnOnce(&mut MethodRouter<MemorySendStream>, SyncSender<(String, String)>) + Send + 'static,
{
    let (deck, worker) = conn_pair(peer(51), peer(52)).expect("memory pair");
    let (log_tx, log_rx) = sync_channel(LOG_CAPACITY);
    thread::Builder::new()
        .name("scripted-session-worker".to_owned())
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

pub(super) fn spawn_scripted(plan: Plan) -> (RpcConn<MemoryConn>, Receiver<(String, String)>) {
    spawn_scripted_with(move |methods, log_tx| {
        methods.register_unary_typed::<SessionCreateRequest, SessionCreateResponse, _, _>(
            METHOD_SESSION_CREATE,
            move |request| {
                let log_tx = log_tx.clone();
                let plan = plan.clone();
                async move {
                    log_tx
                        .try_send((request.project, request.title))
                        .expect("request log has room");
                    match plan {
                        Plan::Respond(response) => Ok(response),
                        Plan::Gated {
                            response,
                            mut release,
                        } => {
                            drop(release.wait_for(|open| *open).await);
                            Ok(response)
                        }
                        Plan::Reset => {
                            Err(RpcError::UnknownMethod(METHOD_SESSION_CREATE.to_owned()))
                        }
                        Plan::Silent { mut release } => {
                            drop(release.wait_for(|open| *open).await);
                            Err(RpcError::UnknownMethod(METHOD_SESSION_CREATE.to_owned()))
                        }
                    }
                }
            },
        );
    })
}

fn spawn_malformed() -> (RpcConn<MemoryConn>, Receiver<(String, String)>) {
    spawn_scripted_with(move |methods, log_tx| {
        methods.register_unary_typed::<SessionCreateRequest, (u8, u8), _, _>(
            METHOD_SESSION_CREATE,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((request.project, request.title))
                        .expect("request log has room");
                    Ok((0, 5))
                }
            },
        );
    })
}

fn host_over_scripted(
    worker_peer: NodeId,
    rpc: RpcConn<MemoryConn>,
) -> (Entity<DeckHost<MemoryConn>>, VisualTestContext) {
    let uplink = memory_uplink_for(worker_peer, rpc);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(worker_peer, "build-01")], None);
    open(deck)
}

fn wait_connected(host: &Entity<DeckHost<MemoryConn>>, cx: &mut VisualTestContext) -> ShellFrame {
    wait(
        "connected",
        || shown(host, cx),
        |frame| matches!(frame.title_bar().link(), Some(LinkState::Connected { .. })),
    )
}

fn confirm_projects_for(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker_peer: NodeId,
) {
    let worker = worker_of(worker_peer);
    let records = [
        (PROJECT_A, "Alpha", "/work/alpha", 1.0),
        (PROJECT_B, "Beta", "/work/beta", 2.0),
    ];
    host.update(cx, |host, _| {
        host.test_ingest_projects(&worker, &projects_node(&records));
    });
}

fn submit(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
    project: &str,
) -> (Delivery, ShellFrame) {
    send(
        host,
        cx,
        chrome(ChromeInput::SubmitSessionCreate {
            worker: worker.clone(),
            project: project.to_owned(),
        }),
    )
}

fn wait_log(log: &Receiver<(String, String)>) -> (String, String) {
    for _ in 0..MAX_ROUNDS {
        match log.try_recv() {
            Ok(fields) => return fields,
            Err(TryRecvError::Empty) => thread::sleep(ROUND_SLEEP),
            Err(TryRecvError::Disconnected) => panic!("worker log closed before a call"),
        }
    }
    panic!("case=request timed out");
}

fn request_fields(project: &str) -> (String, String) {
    (project.to_owned(), "Untitled".to_owned())
}

fn create_state(frame: &ShellFrame, project: &str) -> SessionCreateFrame {
    frame.session_create(project)
}

fn session_titles(frame: &ShellFrame, project: &str) -> Vec<String> {
    frame
        .projects()
        .rows()
        .iter()
        .find(|row| row.id() == project)
        .map(|row| {
            row.sessions()
                .iter()
                .map(|session| session.title().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn send_select_session(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
    session_id: &str,
) -> (Delivery, ShellFrame) {
    send(
        host,
        cx,
        chrome(ChromeInput::SelectSession {
            worker: worker.clone(),
            session_id: session_id.to_owned(),
        }),
    )
}

fn send_select_tab(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
    tab_id: &str,
) -> (Delivery, ShellFrame) {
    send(
        host,
        cx,
        chrome(ChromeInput::SelectTab {
            worker: worker.clone(),
            tab_id: tab_id.to_owned(),
        }),
    )
}

fn assert_selected(frame: &ShellFrame, session: &str, tab: &str) {
    assert_eq!(
        frame.workspace().selected_session().map(|s| s.id()),
        Some(session),
        "case=selected-session"
    );
    assert_eq!(
        frame.workspace().active_tab().map(|t| t.id()),
        Some(tab),
        "case=active-tab"
    );
}

fn submit_accepted_pending(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
    project: &str,
) -> ShellFrame {
    let (delivery, frame) = submit(host, cx, worker, project);
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    assert!(
        create_state(&frame, project).pending(),
        "case=pending-visible"
    );
    assert!(
        session_titles(&frame, project).is_empty(),
        "case=no-optimistic-row"
    );
    assert!(
        host.read_with(cx, |host, _| host.has_session_create(worker, project)),
        "case=host-tracks-pending"
    );
    frame
}

fn connected_host_with_workspace(
    worker_peer: NodeId,
    workspace: Node,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    lattice_deck_model::WorkerId,
) {
    let (rpc, _log) = spawn_scripted(Plan::Respond(SessionCreateResponse::Ok(
        "s-unused".to_owned(),
    )));
    let (host, mut cx) = host_over_scripted(worker_peer, rpc);
    wait_connected(&host, &mut cx);
    let worker = worker_of(worker_peer);
    host.update(&mut cx, |host, _| {
        host.test_ingest_workspace(&worker, &workspace);
    });
    (host, cx, worker)
}

fn wait_initial_demo(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> ShellFrame {
    let initial = wait(
        "initial-projects",
        || shown(host, cx),
        |frame| {
            frame.projects_confirmed()
                && frame
                    .projects()
                    .rows()
                    .iter()
                    .any(|row| row.id() == FIXTURE_PROJECT && !row.sessions().is_empty())
        },
    );
    assert!(
        matches!(&initial.projects().rows()[0], ProjectTreeRow::Known(_)),
        "case=seeded-demo-project-row"
    );
    assert_eq!(
        session_titles(&initial, FIXTURE_PROJECT),
        ["Demo session"],
        "case=seeded-session"
    );
    initial
}

fn wait_created_demo(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> (ShellFrame, String) {
    let frame = wait(
        "session-confirmed",
        || shown(host, cx),
        |frame| {
            let titles = session_titles(frame, FIXTURE_PROJECT);
            titles.len() == 2 && titles.iter().any(|title| title == "Untitled")
        },
    );
    assert_eq!(
        session_titles(&frame, FIXTURE_PROJECT),
        ["Demo session", "Untitled"],
        "case=confirmed-order-and-title"
    );
    let created_id = frame
        .projects()
        .rows()
        .iter()
        .find(|row| row.id() == FIXTURE_PROJECT)
        .and_then(|row| {
            row.sessions()
                .iter()
                .find(|session| session.title() == "Untitled")
                .map(|session| session.id().to_owned())
        })
        .expect("created session row");
    (frame, created_id)
}

#[test]
fn session_create_sends_typed_request_and_waits_for_confirmed_workspace() {
    let (release_tx, release_rx) = watch::channel(false);
    let response = SessionCreateResponse::Ok("s-new".to_owned());
    let (rpc, log) = spawn_scripted(Plan::Gated {
        response,
        release: release_rx,
    });
    let worker_peer = peer(41);
    let (host, mut cx) = host_over_scripted(worker_peer, rpc);
    wait_connected(&host, &mut cx);
    confirm_projects_for(&host, &mut cx, worker_peer);
    let worker = worker_of(worker_peer);

    let _frame = submit_accepted_pending(&host, &mut cx, &worker, PROJECT_A);
    cx.run_until_parked();
    assert_eq!(
        wait_log(&log),
        request_fields(PROJECT_A),
        "case=request-fields"
    );
    assert!(
        create_state(&shown(&host, &mut cx), PROJECT_A).pending(),
        "case=pending-while-response-withheld"
    );

    release_tx.send(true).expect("gate receiver waits");
    let frame = wait(
        "create-ok",
        || shown(&host, &mut cx),
        |frame| create_state(frame, PROJECT_A) == SessionCreateFrame::default(),
    );
    assert!(
        session_titles(&frame, PROJECT_A).is_empty(),
        "case=row-waits-for-confirmed-workspace"
    );
    assert!(
        !host.read_with(&cx, |host, _| host.has_session_create(&worker, PROJECT_A)),
        "case=host-pending-cleared"
    );

    let workspace = workspace_node(vec![session_node(
        "s-new",
        PROJECT_A,
        "Untitled",
        Vec::new(),
    )]);
    host.update(&mut cx, |host, _| {
        host.test_ingest_workspace(&worker, &workspace);
    });
    let frame = shown(&host, &mut cx);
    assert_eq!(
        session_titles(&frame, PROJECT_A),
        ["Untitled"],
        "case=confirmed-row-appears"
    );
    assert_eq!(
        frame
            .workspace()
            .selected_session()
            .map(|session| session.id()),
        Some("s-new"),
        "case=first-session-selected"
    );
}

#[test]
fn rejected_session_create_records_typed_code_and_clears_pending() {
    for (case, error, want) in [
        (
            "bounds",
            WorkspaceError::BoundsExceeded,
            "session.bounds_exceeded",
        ),
        (
            "unknown-project",
            WorkspaceError::UnknownProject,
            "session.unknown_project",
        ),
    ] {
        let (rpc, log) = spawn_scripted(Plan::Respond(SessionCreateResponse::Error(error)));
        let worker_peer = peer(42);
        let (host, mut cx) = host_over_scripted(worker_peer, rpc);
        wait_connected(&host, &mut cx);
        confirm_projects_for(&host, &mut cx, worker_peer);
        let worker = worker_of(worker_peer);

        let (delivery, _) = submit(&host, &mut cx, &worker, PROJECT_A);
        assert_eq!(delivery, Delivery::Accepted, "case={case}:accepted");
        let frame = wait(
            case,
            || shown(&host, &mut cx),
            |frame| create_state(frame, PROJECT_A).code().is_some(),
        );
        assert_eq!(
            create_state(&frame, PROJECT_A).code(),
            Some(want),
            "case={case}:typed-code"
        );
        assert!(
            session_titles(&frame, PROJECT_A).is_empty(),
            "case={case}:no-optimistic-row"
        );
        assert_eq!(
            wait_log(&log),
            request_fields(PROJECT_A),
            "case={case}:request-fields"
        );
    }
}

#[test]
fn malformed_and_transport_outcomes_record_outcome_unknown() {
    for (name, worker_peer) in [("malformed", peer(43)), ("reset", peer(44))] {
        let (rpc, log) = if name == "malformed" {
            spawn_malformed()
        } else {
            spawn_scripted(Plan::Reset)
        };
        let (host, mut cx) = host_over_scripted(worker_peer, rpc);
        wait_connected(&host, &mut cx);
        confirm_projects_for(&host, &mut cx, worker_peer);
        let worker = worker_of(worker_peer);

        let (delivery, _) = submit(&host, &mut cx, &worker, PROJECT_A);
        assert_eq!(delivery, Delivery::Accepted, "case={name}:accepted");
        let frame = wait(
            name,
            || shown(&host, &mut cx),
            |frame| create_state(frame, PROJECT_A).code().is_some(),
        );
        assert_eq!(
            create_state(&frame, PROJECT_A).code(),
            Some("session.outcome_unknown"),
            "case={name}:conservative-code"
        );
        assert!(
            session_titles(&frame, PROJECT_A).is_empty(),
            "case={name}:no-row"
        );
        assert_eq!(
            wait_log(&log),
            request_fields(PROJECT_A),
            "case={name}:request-fields"
        );
    }
}

#[test]
fn offline_session_create_is_refused_without_sending() {
    let worker_peer = peer(45);
    let (io, _live_pins, _shutdowns) =
        TestIo::plain(peer(1), vec![super::pending_uplink(worker_peer)]);
    let deck = test_host(io, vec![pinned(worker_peer, "build-01")], None);
    let (host, mut cx) = open(deck);
    confirm_projects_for(&host, &mut cx, worker_peer);
    let worker = worker_of(worker_peer);

    let (delivery, frame) = submit(&host, &mut cx, &worker, PROJECT_A);
    assert_eq!(delivery, Delivery::Refused, "case=refused");
    assert_eq!(
        create_state(&frame, PROJECT_A).code(),
        Some("session.offline"),
        "case=offline-code"
    );
    assert!(session_titles(&frame, PROJECT_A).is_empty(), "case=no-row");
}

#[test]
fn submit_without_a_known_worker_is_refused() {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let (host, mut cx) = open(test_host(io, Vec::new(), None));
    let unknown = lattice_deck_model::WorkerId::new("unknown").expect("worker id");
    let (delivery, frame) = submit(&host, &mut cx, &unknown, PROJECT_A);
    assert_eq!(delivery, Delivery::Refused, "case=refused");
    assert_eq!(
        create_state(&frame, PROJECT_A),
        SessionCreateFrame::default(),
        "case=no-state"
    );
}

#[test]
fn rebind_fails_in_flight_session_create_and_unblocks_resubmit() {
    let (old_release_tx, old_release_rx) = watch::channel(false);
    let (old_rpc, old_log) = spawn_scripted(Plan::Silent {
        release: old_release_rx,
    });
    let worker_peer = peer(46);
    let (host, mut cx) = host_over_scripted(worker_peer, old_rpc);
    wait_connected(&host, &mut cx);
    confirm_projects_for(&host, &mut cx, worker_peer);
    let worker = worker_of(worker_peer);
    let (_, frame) = submit(&host, &mut cx, &worker, PROJECT_A);
    assert!(
        create_state(&frame, PROJECT_A).pending(),
        "case=pending-before-rebind"
    );
    cx.run_until_parked();
    assert_eq!(wait_log(&old_log), request_fields(PROJECT_A));

    let new_response = SessionCreateResponse::Ok("s-new".to_owned());
    let (new_rpc, _new_log) = spawn_scripted(Plan::Respond(new_response));
    host.update(&mut cx, |host, cx| host.bind(worker_peer, new_rpc, cx));
    cx.run_until_parked();
    let frame = shown(&host, &mut cx);
    assert_eq!(
        create_state(&frame, PROJECT_A).code(),
        Some("session.outcome_unknown"),
        "case=rebind-conservative-code"
    );

    let (delivery, _) = submit(&host, &mut cx, &worker, PROJECT_A);
    assert_eq!(delivery, Delivery::Accepted, "case=resubmit-accepted");
    wait(
        "rebind-resubmit-ok",
        || shown(&host, &mut cx),
        |frame| create_state(frame, PROJECT_A) == SessionCreateFrame::default(),
    );
    old_release_tx.send(true).expect("old gate receiver waits");
}

fn pending_request_host(
    worker_peer: NodeId,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    watch::Sender<bool>,
    lattice_deck_model::WorkerId,
) {
    let (release_tx, release_rx) = watch::channel(false);
    let (rpc, log) = spawn_scripted(Plan::Silent {
        release: release_rx,
    });
    let (host, mut cx) = host_over_scripted(worker_peer, rpc);
    wait_connected(&host, &mut cx);
    confirm_projects_for(&host, &mut cx, worker_peer);
    let worker = worker_of(worker_peer);
    let (delivery, frame) = submit(&host, &mut cx, &worker, PROJECT_A);
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    assert!(create_state(&frame, PROJECT_A).pending(), "case=pending");
    cx.run_until_parked();
    assert_eq!(wait_log(&log), request_fields(PROJECT_A));
    (host, cx, release_tx, worker)
}

#[test]
fn connection_close_fails_pending_session_create_conservatively() {
    let worker_peer = peer(47);
    let (host, mut cx, release, _worker) = pending_request_host(worker_peer);
    host.update(&mut cx, |host, cx| {
        host.set_connection(
            worker_peer,
            Connection::Closed {
                code: "reliable.closed",
            },
            cx,
        );
    });
    let frame = shown(&host, &mut cx);
    assert_eq!(
        create_state(&frame, PROJECT_A).code(),
        Some("session.outcome_unknown"),
        "case=close-code"
    );
    release.send(true).expect("gate receiver waits");
}

#[test]
fn core_link_loss_fails_pending_session_create_conservatively() {
    let worker_peer = peer(48);
    let (host, mut cx, release, _worker) = pending_request_host(worker_peer);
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
    let frame = shown(&host, &mut cx);
    assert_eq!(
        create_state(&frame, PROJECT_A).code(),
        Some("session.outcome_unknown"),
        "case=core-loss-code"
    );
    release.send(true).expect("gate receiver waits");
}

#[test]
fn host_selection_and_tab_inputs_update_device_local_frame_state() {
    let worker_peer = peer(49);
    let workspace = workspace_node(vec![
        session_node(
            "s1",
            PROJECT_A,
            "One",
            vec![tab_node("t1", "A"), tab_node("t2", "B")],
        ),
        session_node(
            "s2",
            PROJECT_B,
            "Two",
            vec![tab_node("t3", "C"), tab_node("t4", "D")],
        ),
    ]);
    let (host, mut cx, worker) = connected_host_with_workspace(worker_peer, workspace);
    let frame = shown(&host, &mut cx);
    assert_selected(&frame, "s1", "t1");

    let (delivery, frame) = send_select_session(&host, &mut cx, &worker, "s2");
    assert_eq!(delivery, Delivery::Accepted, "case=select-session");
    assert_selected(&frame, "s2", "t3");

    let (delivery, frame) = send_select_tab(&host, &mut cx, &worker, "t4");
    assert_eq!(delivery, Delivery::Accepted, "case=select-tab");
    assert_selected(&frame, "s2", "t4");

    let (delivery, frame) = send_select_session(&host, &mut cx, &worker, "s1");
    assert_eq!(delivery, Delivery::Accepted, "case=select-back");
    assert_selected(&frame, "s1", "t1");

    let (delivery, frame) = send_select_session(&host, &mut cx, &worker, "absent");
    assert_eq!(delivery, Delivery::Refused, "case=invalid-session-refused");
    assert_selected(&frame, "s1", "t1");
}

#[test]
fn host_selection_restores_remembered_tab_per_session() {
    let worker_peer = peer(41);
    let workspace = workspace_node(vec![
        session_node(
            "s1",
            PROJECT_A,
            "One",
            vec![tab_node("t1", "A"), tab_node("t2", "B")],
        ),
        session_node("s2", PROJECT_B, "Two", vec![tab_node("t3", "C")]),
    ]);
    let (host, mut cx, worker) = connected_host_with_workspace(worker_peer, workspace);
    let (delivery, frame) = send_select_tab(&host, &mut cx, &worker, "t2");
    assert_eq!(delivery, Delivery::Accepted, "case=t2");
    assert_selected(&frame, "s1", "t2");
    send_select_session(&host, &mut cx, &worker, "s2");
    let (delivery, frame) = send_select_session(&host, &mut cx, &worker, "s1");
    assert_eq!(delivery, Delivery::Accepted, "case=back");
    assert_selected(&frame, "s1", "t2");
}

#[test]
fn demo_worker_session_create_confirms_untitled_row_and_selection() {
    let (deck, _probe) = connect();
    let (host, mut cx) = open(deck);
    let worker = worker_of(NodeId::from_bytes(WORKER_NODE));
    let _initial = wait_initial_demo(&host, &mut cx);

    let (delivery, _frame) = submit(&host, &mut cx, &worker, FIXTURE_PROJECT);
    assert_eq!(delivery, Delivery::Accepted, "case=submitted");
    let (_frame, created_id) = wait_created_demo(&host, &mut cx);

    let (delivery, frame) = send_select_session(&host, &mut cx, &worker, &created_id);
    assert_eq!(delivery, Delivery::Accepted, "case=select-new");
    let latest_id = frame
        .projects()
        .rows()
        .iter()
        .find(|row| row.id() == FIXTURE_PROJECT)
        .and_then(|row| row.sessions().last())
        .map(|session| session.id().to_owned())
        .expect("new session id");
    assert_eq!(
        frame.workspace().selected_session().map(|s| s.id()),
        Some(latest_id.as_str()),
        "case=new-session-selected"
    );

    let (_, frame) = send_select_session(&host, &mut cx, &worker, "session-1");
    assert_selected(&frame, "session-1", "tab-1");
    assert_eq!(
        session_titles(&frame, FIXTURE_PROJECT).len(),
        2,
        "case=two-confirmed-sessions"
    );
}
