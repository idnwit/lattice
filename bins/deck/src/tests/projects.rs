//! Host project-create tests: typed `project.create` over the real
//! `PlatformRpc` path, outcome mapping, offline refusal, rebind, and the
//! confirmed `/projects` row of the demo worker.

use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;

use gpui::{Entity, VisualTestContext};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    ChromeInput, LinkState, ProjectCreateFields, ProjectCreateFrame, ProjectTreeRow, ShellFrame,
};
use lattice_link_contract::{NodeId, PeerState};
use lattice_node::PeerStatus;
use lattice_reliable_memory::{MemoryConn, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_workspace::{ProjectCreateRequest, ProjectCreateResponse, ProjectError};
use tokio::sync::watch;

use super::{
    MAX_ROUNDS, ROUND_SLEEP, TestIo, chrome, connect, memory_uplink_for, open, peer, pinned, send,
    shown, test_host, wait, worker_of,
};
use crate::host::DeckHost;
use crate::link::Connection;

const LOG_CAPACITY: usize = 8;

/// Scripted answer of one test worker for `project.create`.
#[derive(Clone)]
enum Plan {
    Respond(ProjectCreateResponse),
    Gated {
        response: ProjectCreateResponse,
        release: watch::Receiver<bool>,
    },
    Reset,
    Silent {
        release: watch::Receiver<bool>,
    },
}

/// One scripted worker registers `project.create` and serves the connection.
fn spawn_scripted_with<F>(register: F) -> (RpcConn<MemoryConn>, Receiver<(String, String)>)
where
    F: FnOnce(&mut MethodRouter<MemorySendStream>, SyncSender<(String, String)>) + Send + 'static,
{
    let (deck, worker) = conn_pair(peer(201), peer(202)).expect("memory pair");
    let (log_tx, log_rx) = sync_channel(LOG_CAPACITY);
    thread::Builder::new()
        .name("scripted-project-worker".to_owned())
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

/// A worker answering `project.create` per `plan` with canonical responses.
fn spawn_scripted(plan: Plan) -> (RpcConn<MemoryConn>, Receiver<(String, String)>) {
    spawn_scripted_with(move |methods, log_tx| {
        methods.register_unary_typed::<ProjectCreateRequest, ProjectCreateResponse, _, _>(
            "project.create",
            move |request| {
                let log_tx = log_tx.clone();
                let plan = plan.clone();
                async move {
                    log_tx
                        .try_send((request.name, request.folder))
                        .expect("request log has room");
                    match plan {
                        Plan::Respond(response) => Ok(response),
                        Plan::Gated {
                            response,
                            mut release,
                        } => {
                            // A dropped gate sender also releases the held call.
                            drop(release.wait_for(|open| *open).await);
                            Ok(response)
                        }
                        Plan::Reset => Err(RpcError::UnknownMethod("project.create".to_owned())),
                        Plan::Silent { mut release } => {
                            drop(release.wait_for(|open| *open).await);
                            Err(RpcError::UnknownMethod("project.create".to_owned()))
                        }
                    }
                }
            },
        );
    })
}

/// A worker answering `project.create` with non-canonically decodable bytes.
fn spawn_malformed() -> (RpcConn<MemoryConn>, Receiver<(String, String)>) {
    spawn_scripted_with(move |methods, log_tx| {
        methods.register_unary_typed::<ProjectCreateRequest, (u8, u8), _, _>(
            "project.create",
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send((request.name, request.folder))
                        .expect("request log has room");
                    // Canonical postcard for variant 0 with a truncated string.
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

fn open_project_dialog(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> ShellFrame {
    let (delivery, frame) = send(host, cx, chrome(ChromeInput::OpenProjectCreate));
    assert_eq!(delivery, Delivery::Accepted, "case=open-dialog");
    assert!(
        matches!(
            frame.project_create(),
            ProjectCreateFrame::Dialog(dialog) if !dialog.pending()
        ),
        "case=idle-dialog"
    );
    frame
}

fn submit_project(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    name: &str,
    folder: &str,
) -> (Delivery, ShellFrame) {
    let fields = ProjectCreateFields::try_new(name, folder).expect("fields within bounds");
    send(host, cx, chrome(ChromeInput::SubmitProjectCreate(fields)))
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

fn dialog_error(frame: &ShellFrame) -> Option<&'static str> {
    match frame.project_create() {
        ProjectCreateFrame::Dialog(dialog) => dialog.error(),
        ProjectCreateFrame::Closed => None,
    }
}

fn dialog_pending(frame: &ShellFrame) -> bool {
    matches!(
        frame.project_create(),
        ProjectCreateFrame::Dialog(dialog) if dialog.pending()
    )
}

fn request_fields(name: &str, folder: &str) -> (String, String) {
    (name.to_owned(), folder.to_owned())
}

fn row_name(row: &ProjectTreeRow) -> Option<&str> {
    match row {
        ProjectTreeRow::Known(row) => Some(row.name()),
        ProjectTreeRow::Unknown(_) => None,
    }
}

fn has_project(frame: &ShellFrame, name: &str) -> bool {
    frame
        .projects()
        .rows()
        .iter()
        .any(|row| row_name(row) == Some(name))
}

#[test]
fn valid_create_sends_typed_request_and_closes_on_ok_without_optimistic_row() {
    let (release_tx, release_rx) = watch::channel(false);
    let response = ProjectCreateResponse::Ok("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a".to_owned());
    let (rpc, log) = spawn_scripted(Plan::Gated {
        response,
        release: release_rx,
    });
    let worker_peer = peer(210);
    let (host, mut cx) = host_over_scripted(worker_peer, rpc);
    wait_connected(&host, &mut cx);
    open_project_dialog(&host, &mut cx);

    let (delivery, frame) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    assert!(dialog_pending(&frame), "case=pending-visible");
    assert!(!has_project(&frame, "Apollo"), "case=no-optimistic-row");
    cx.run_until_parked();

    assert_eq!(
        wait_log(&log),
        request_fields("Apollo", "/work/apollo"),
        "case=request-fields"
    );
    assert!(
        dialog_pending(&shown(&host, &mut cx)),
        "case=pending-while-response-withheld"
    );

    release_tx.send(true).expect("gate receiver waits");
    let frame = wait(
        "create-ok",
        || shown(&host, &mut cx),
        |frame| *frame.project_create() == ProjectCreateFrame::Closed,
    );
    assert_eq!(
        frame.project_create(),
        &ProjectCreateFrame::Closed,
        "case=closed-on-ok"
    );
    assert!(
        !has_project(&frame, "Apollo"),
        "case=row-comes-only-from-confirmed-projects"
    );
}

#[test]
fn rejected_create_keeps_dialog_open_with_typed_error_code() {
    let (rpc, log) = spawn_scripted(Plan::Respond(ProjectCreateResponse::Error(
        ProjectError::DuplicateName,
    )));
    let worker_peer = peer(211);
    let (host, mut cx) = host_over_scripted(worker_peer, rpc);
    wait_connected(&host, &mut cx);
    open_project_dialog(&host, &mut cx);

    let (delivery, _) = submit_project(&host, &mut cx, "Demo project", "/work/other");
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    let frame = wait(
        "create-rejected",
        || shown(&host, &mut cx),
        |frame| dialog_error(frame).is_some(),
    );
    assert_eq!(
        dialog_error(&frame),
        Some("project.duplicate_name"),
        "case=typed-code"
    );
    assert!(!dialog_pending(&frame), "case=pending-cleared");
    assert!(
        matches!(frame.project_create(), ProjectCreateFrame::Dialog(_)),
        "case=dialog-stays-open"
    );
    assert!(
        !has_project(&frame, "Demo project"),
        "case=no-optimistic-row"
    );
    assert_eq!(
        wait_log(&log),
        request_fields("Demo project", "/work/other"),
        "case=request-fields"
    );
}

#[test]
fn malformed_and_transport_outcomes_keep_dialog_open_conservatively() {
    for (name, worker_peer) in [("malformed", peer(212)), ("reset", peer(213))] {
        let (rpc, log) = if name == "malformed" {
            spawn_malformed()
        } else {
            spawn_scripted(Plan::Reset)
        };
        let (host, mut cx) = host_over_scripted(worker_peer, rpc);
        wait_connected(&host, &mut cx);
        open_project_dialog(&host, &mut cx);

        let (delivery, _) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
        assert_eq!(delivery, Delivery::Accepted, "case={name}:accepted");
        let frame = wait(
            name,
            || shown(&host, &mut cx),
            |frame| dialog_error(frame).is_some(),
        );
        assert_eq!(
            dialog_error(&frame),
            Some("project.outcome_unknown"),
            "case={name}:conservative-code"
        );
        assert!(!dialog_pending(&frame), "case={name}:pending-cleared");
        assert!(
            matches!(frame.project_create(), ProjectCreateFrame::Dialog(_)),
            "case={name}:dialog-open"
        );
        assert!(!has_project(&frame, "Apollo"), "case={name}:no-row");
        assert_eq!(
            wait_log(&log),
            request_fields("Apollo", "/work/apollo"),
            "case={name}:request-fields"
        );
    }
}

#[test]
fn offline_submit_is_refused_without_sending() {
    let worker_peer = peer(214);
    let (io, _live_pins, _shutdowns) =
        TestIo::plain(peer(1), vec![super::pending_uplink(worker_peer)]);
    let deck = test_host(io, vec![pinned(worker_peer, "build-01")], None);
    let (host, mut cx) = open(deck);
    let frame = shown(&host, &mut cx);
    assert!(
        !matches!(frame.title_bar().link(), Some(LinkState::Connected { .. })),
        "case=offline-precondition"
    );
    open_project_dialog(&host, &mut cx);

    let (delivery, frame) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
    assert_eq!(delivery, Delivery::Refused, "case=refused");
    assert_eq!(
        dialog_error(&frame),
        Some("project.offline"),
        "case=offline-code"
    );
    assert!(!dialog_pending(&frame), "case=pending-cleared");
    assert!(
        matches!(frame.project_create(), ProjectCreateFrame::Dialog(_)),
        "case=dialog-open"
    );
    assert!(!has_project(&frame, "Apollo"), "case=no-row");
}

#[test]
fn open_without_active_worker_is_refused() {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let (host, mut cx) = open(test_host(io, Vec::new(), None));
    let (delivery, frame) = send(&host, &mut cx, chrome(ChromeInput::OpenProjectCreate));
    assert_eq!(delivery, Delivery::Refused, "case=refused");
    assert_eq!(
        frame.project_create(),
        &ProjectCreateFrame::Closed,
        "case=no-dialog"
    );
}

#[test]
fn rebind_fails_in_flight_create_conservatively_and_unblocks_submit() {
    let (old_release_tx, old_release_rx) = watch::channel(false);
    let (old_rpc, old_log) = spawn_scripted(Plan::Silent {
        release: old_release_rx,
    });
    let worker_peer = peer(215);
    let (host, mut cx) = host_over_scripted(worker_peer, old_rpc);
    wait_connected(&host, &mut cx);
    open_project_dialog(&host, &mut cx);
    let (_, frame) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
    assert!(dialog_pending(&frame), "case=pending-before-rebind");
    cx.run_until_parked();
    let _first = wait_log(&old_log);

    let new_response = ProjectCreateResponse::Ok("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a".to_owned());
    let (new_rpc, _new_log) = spawn_scripted(Plan::Respond(new_response));
    host.update(&mut cx, |host, cx| host.bind(worker_peer, new_rpc, cx));
    cx.run_until_parked();
    let frame = shown(&host, &mut cx);
    assert_eq!(
        dialog_error(&frame),
        Some("project.outcome_unknown"),
        "case=rebind-conservative-code"
    );
    assert!(!dialog_pending(&frame), "case=rebind-clears-pending");

    let (delivery, _) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
    assert_eq!(delivery, Delivery::Accepted, "case=resubmit-accepted");
    let frame = wait(
        "rebind-resubmit-ok",
        || shown(&host, &mut cx),
        |frame| *frame.project_create() == ProjectCreateFrame::Closed,
    );
    assert_eq!(frame.project_create(), &ProjectCreateFrame::Closed);
    old_release_tx.send(true).expect("old gate receiver waits");
}

#[test]
fn demo_worker_project_row_appears_only_after_confirmed_projects_update() {
    let (deck, _probe) = connect();
    let (host, mut cx) = open(deck);
    let initial = wait(
        "initial-projects",
        || shown(&host, &mut cx),
        |frame| frame.projects_confirmed() && has_project(frame, "Demo project"),
    );
    assert_eq!(
        initial.projects().rows().len(),
        1,
        "case=one-seeded-project"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let folder = std::fs::canonicalize(dir.path())
        .expect("temp dir canonicalizes")
        .to_string_lossy()
        .into_owned();
    open_project_dialog(&host, &mut cx);
    let (delivery, frame) = submit_project(&host, &mut cx, "Apollo", &folder);
    assert_eq!(delivery, Delivery::Accepted, "case=submitted");
    assert!(dialog_pending(&frame), "case=pending-before-confirmation");
    assert!(
        !has_project(&frame, "Apollo"),
        "case=no-optimistic-row-before-confirmation"
    );

    let frame = wait(
        "project-confirmed",
        || shown(&host, &mut cx),
        |frame| {
            *frame.project_create() == ProjectCreateFrame::Closed && has_project(frame, "Apollo")
        },
    );
    let rows = frame.projects().rows();
    let names: Vec<&str> = rows.iter().filter_map(row_name).collect();
    assert_eq!(
        names,
        ["Demo project", "Apollo"],
        "case=created-order-and-confirmed-row"
    );
    let ProjectTreeRow::Known(row) = rows.last().expect("Apollo row") else {
        panic!("expected a known Apollo project row");
    };
    assert_eq!(row.folder(), folder, "case=folder-confirmed");
    assert!(row.sessions().is_empty(), "case=sessions-empty");
    drop(dir);
}

fn pending_request_host(
    worker_peer: NodeId,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    watch::Sender<bool>,
) {
    let (release_tx, release_rx) = watch::channel(false);
    let (rpc, log) = spawn_scripted(Plan::Silent {
        release: release_rx,
    });
    let (host, mut cx) = host_over_scripted(worker_peer, rpc);
    wait_connected(&host, &mut cx);
    open_project_dialog(&host, &mut cx);
    let (delivery, frame) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
    assert_eq!(delivery, Delivery::Accepted, "case=accepted");
    assert!(dialog_pending(&frame), "case=pending");
    cx.run_until_parked();
    assert_eq!(
        wait_log(&log),
        request_fields("Apollo", "/work/apollo"),
        "case=request-fields"
    );
    (host, cx, release_tx)
}

#[test]
fn connection_close_fails_pending_create_conservatively() {
    let worker_peer = peer(216);
    let (host, mut cx, release) = pending_request_host(worker_peer);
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
        dialog_error(&frame),
        Some("project.outcome_unknown"),
        "case=close-code"
    );
    assert!(!dialog_pending(&frame), "case=pending-cleared");
    assert!(
        matches!(frame.project_create(), ProjectCreateFrame::Dialog(_)),
        "case=dialog-open"
    );
    release.send(true).expect("gate receiver waits");
}

#[test]
fn core_link_loss_fails_pending_create_conservatively() {
    let worker_peer = peer(217);
    let (host, mut cx, release) = pending_request_host(worker_peer);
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
        dialog_error(&frame),
        Some("project.outcome_unknown"),
        "case=core-loss-code"
    );
    assert!(!dialog_pending(&frame), "case=pending-cleared");
    assert!(
        matches!(
            frame.title_bar().link(),
            Some(LinkState::Offline { code: "peer.lost" })
        ),
        "case=link-offline"
    );
    release.send(true).expect("gate receiver waits");
}

/// Opens a host over two gated scripted workers, returning both release
/// gates, both request logs, and worker B's id.
#[expect(
    clippy::type_complexity,
    reason = "test fixture bundles the two scripted workers, their gates, and logs"
)]
fn two_worker_gated_host() -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    watch::Sender<bool>,
    watch::Sender<bool>,
    Receiver<(String, String)>,
    Receiver<(String, String)>,
    lattice_deck_model::WorkerId,
) {
    let peer_a = peer(218);
    let peer_b = peer(219);
    let (release_a_tx, release_a_rx) = watch::channel(false);
    let (release_b_tx, release_b_rx) = watch::channel(false);
    let response = ProjectCreateResponse::Ok("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a".to_owned());
    let (rpc_a, log_a) = spawn_scripted(Plan::Gated {
        response: response.clone(),
        release: release_a_rx,
    });
    let (rpc_b, log_b) = spawn_scripted(Plan::Gated {
        response,
        release: release_b_rx,
    });
    let (io, _live_pins, _shutdowns) = TestIo::plain(
        peer(1),
        vec![
            memory_uplink_for(peer_a, rpc_a),
            memory_uplink_for(peer_b, rpc_b),
        ],
    );
    let deck = test_host(
        io,
        vec![pinned(peer_a, "alpha"), pinned(peer_b, "beta")],
        None,
    );
    let (host, mut cx) = open(deck);
    wait_connected(&host, &mut cx);
    (
        host,
        cx,
        release_a_tx,
        release_b_tx,
        log_a,
        log_b,
        worker_of(peer_b),
    )
}

fn wait_project_cleared(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
) {
    for _ in 0..MAX_ROUNDS {
        cx.run_until_parked();
        if !host.read_with(cx, |host, _| host.has_project_create(worker)) {
            return;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=project-create did not clear");
}

#[test]
fn host_keeps_pending_creates_independent_per_worker() {
    let (host, mut cx, release_a_tx, release_b_tx, log_a, log_b, peer_b_id) =
        two_worker_gated_host();
    open_project_dialog(&host, &mut cx);
    let (_, frame) = submit_project(&host, &mut cx, "Apollo", "/work/apollo");
    assert!(dialog_pending(&frame), "case=a-pending");
    cx.run_until_parked();
    assert_eq!(
        wait_log(&log_a),
        request_fields("Apollo", "/work/apollo"),
        "case=a-request"
    );
    send(&host, &mut cx, chrome(ChromeInput::CloseProjectCreate));
    send(
        &host,
        &mut cx,
        chrome(ChromeInput::SelectWorker(peer_b_id.clone())),
    );
    wait(
        "beta-connected",
        || shown(&host, &mut cx),
        |frame| {
            frame.title_bar().worker_title() == "beta"
                && matches!(frame.title_bar().link(), Some(LinkState::Connected { .. }))
        },
    );
    open_project_dialog(&host, &mut cx);
    let opened = shown(&host, &mut cx);
    assert_eq!(dialog_worker(&opened), &peer_b_id, "case=b-dialog-bound");
    assert!(!dialog_pending(&opened), "case=b-dialog-own-idle");
    let (delivery, frame) = submit_project(&host, &mut cx, "Beta", "/work/beta");
    assert_eq!(delivery, Delivery::Accepted, "case=b-accepted");
    assert!(dialog_pending(&frame), "case=b-pending");
    cx.run_until_parked();
    assert_eq!(
        wait_log(&log_b),
        request_fields("Beta", "/work/beta"),
        "case=b-request"
    );

    release_a_tx.send(true).expect("a gate receiver waits");
    wait_project_cleared(&host, &mut cx, &worker_of(peer(218)));
    let frame = shown(&host, &mut cx);
    assert_eq!(dialog_worker(&frame), &peer_b_id, "case=b-still-bound");
    assert!(dialog_pending(&frame), "case=b-still-pending");
    assert_eq!(dialog_error(&frame), None, "case=b-no-a-error");

    release_b_tx.send(true).expect("b gate receiver waits");
    let frame = wait(
        "b-ok",
        || shown(&host, &mut cx),
        |frame| *frame.project_create() == ProjectCreateFrame::Closed,
    );
    assert_eq!(frame.project_create(), &ProjectCreateFrame::Closed);
}

fn dialog_worker(frame: &ShellFrame) -> &lattice_deck_model::WorkerId {
    match frame.project_create() {
        ProjectCreateFrame::Dialog(dialog) => dialog.worker(),
        ProjectCreateFrame::Closed => panic!("expected project dialog"),
    }
}
