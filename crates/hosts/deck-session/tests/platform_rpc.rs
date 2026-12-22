//! Typed platform RPC plumbing against a scripted worker: exact method
//! names, canonical request bytes, typed success and error decode, and the
//! malformed/transport distinction. No model, no sequencing.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::rc::Rc;

use bytes::Bytes;
use common::{Task, memory_pair, poll_tasks, run_until};
use lattice_deck_session::{PlatformOutcome, PlatformRpc};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_workspace::{
    InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest, InstanceCreateResponse,
    InstanceError, PlacementAttachRequest, PlacementAttachResponse, PlacementDetachRequest,
    PlacementDetachResponse, ProjectCreateRequest, ProjectCreateResponse, ProjectError,
    ProjectRemoveRequest, ProjectRemoveResponse, ProjectRenameRequest, ProjectRenameResponse,
    SessionCreateRequest, SessionCreateResponse, SessionKillRequest, SessionKillResponse,
    SessionRenameRequest, SessionRenameResponse, TabCloseRequest, TabCloseResponse,
    TabCreateRequest, TabCreateResponse, TabKillRequest, TabKillResponse, TabRenameRequest,
    TabRenameResponse, WorkspaceError, encode_canonical,
};
use tokio::sync::mpsc;
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;

/// What the scripted worker does with one call.
#[derive(Clone)]
enum Plan {
    /// Answer with exactly these response frame bytes.
    Respond(Bytes),
    /// Refuse the call so its stream resets without a response frame.
    Reset,
    /// Never answer; the call hangs until the caller side goes away.
    Silent,
}

type Log = (String, Bytes);

/// Scripted worker: exact-method raw unary handlers recording the method
/// name and exact request bytes of every call, answering per `Plan`.
struct Worker {
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming_tx: mpsc::Sender<Incoming<MemorySendStream, MemoryRecvStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    log: mpsc::Receiver<Log>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, scripts: &[(&'static str, Plan)]) -> Self {
        let (log_tx, log) = mpsc::channel(64);
        let mut methods = MethodRouter::new();
        for (method, plan) in scripts {
            let log_tx = log_tx.clone();
            let plan = plan.clone();
            let name = (*method).to_owned();
            methods.register_unary(method, move |payload: Bytes| {
                let log_tx = log_tx.clone();
                let plan = plan.clone();
                let name = name.clone();
                async move {
                    log_tx.send((name.clone(), payload)).await.expect("log");
                    match plan {
                        Plan::Respond(bytes) => Ok(bytes),
                        Plan::Reset => Err(RpcError::UnknownMethod(name)),
                        Plan::Silent => std::future::pending().await,
                    }
                }
            });
        }
        let (incoming_tx, incoming) = mpsc::channel(16);
        let mut worker = Self {
            methods: Rc::new(methods),
            incoming_tx,
            incoming,
            log,
            tasks: Vec::new(),
        };
        worker.attach(rpc);
        worker
    }

    fn attach(&mut self, rpc: RpcConn<MemoryConn>) {
        let incoming_tx = self.incoming_tx.clone();
        self.tasks.push(Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        }));
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(call) => {
                    let methods = Rc::clone(&self.methods);
                    self.tasks.push(Box::pin(async move {
                        drop(methods.dispatch(call).await);
                    }));
                }
                Incoming::Channel(_) => panic!("case=unexpected-channel"),
            }
        }
    }

    /// Every recorded `(method, request-bytes)` pair so far.
    fn logged(&mut self) -> Vec<Log> {
        let mut logged = Vec::new();
        while let Ok(entry) = self.log.try_recv() {
            logged.push(entry);
        }
        logged
    }
}

/// Nonblocking receiver poll: `Some(Transport)` when the call task is gone,
/// `None` while the call is still in flight.
fn try_outcome<T, E>(
    receiver: &mut oneshot::Receiver<PlatformOutcome<T, E>>,
) -> Option<PlatformOutcome<T, E>> {
    match receiver.try_recv() {
        Ok(outcome) => Some(outcome),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Closed) => Some(PlatformOutcome::Transport),
    }
}

/// Starts one call and drives worker and tasks until it resolves.
fn finish<T, E>(
    worker: &mut Worker,
    receiver: oneshot::Receiver<PlatformOutcome<T, E>>,
    task: Task,
) -> PlatformOutcome<T, E> {
    let mut receiver = receiver;
    let mut tasks: Vec<Task> = vec![task];
    let mut result = None;
    run_until("finish", || {
        worker.step();
        poll_tasks(&mut tasks);
        result = try_outcome(&mut receiver);
        result.is_some()
    });
    result.expect("resolved")
}

fn project_request() -> ProjectCreateRequest {
    ProjectCreateRequest {
        name: "lattice".to_owned(),
        folder: "/work/lattice".to_owned(),
    }
}

fn close_request() -> InstanceCloseRequest {
    InstanceCloseRequest {
        iid: "44444444444444444444444444444444".to_owned(),
    }
}

#[test]
fn project_create_ok_roundtrip() {
    let (deck, worker_rpc) = memory_pair();
    let id = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a".to_owned();
    let response = encode_canonical(&ProjectCreateResponse::Ok(id.clone()));
    let mut worker = Worker::new(
        worker_rpc,
        &[("project.create", Plan::Respond(response.into()))],
    );
    let platform = PlatformRpc::new(deck);
    let request = project_request();
    let want_bytes = encode_canonical(&request);
    let (outcome, task) = platform.project_create(request);
    let result = finish(&mut worker, outcome, task);
    assert_eq!(result, PlatformOutcome::Ok(id), "case=ok");
    assert_eq!(
        worker.logged(),
        vec![("project.create".to_owned(), Bytes::from(want_bytes))],
        "case=method-and-canonical-bytes"
    );
}

#[test]
fn project_create_rejected_preserves_typed_error() {
    let (deck, worker_rpc) = memory_pair();
    let response = encode_canonical(&ProjectCreateResponse::Error(ProjectError::DuplicateName));
    let mut worker = Worker::new(
        worker_rpc,
        &[("project.create", Plan::Respond(response.into()))],
    );
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.project_create(project_request());
    let result = finish(&mut worker, outcome, task);
    assert_eq!(
        result,
        PlatformOutcome::Rejected(ProjectError::DuplicateName),
        "case=rejected"
    );
}

const SID: &str = "11111111111111111111111111111111";
const TID: &str = "22222222222222222222222222222222";
const PID: &str = "33333333333333333333333333333333";
const INSTANCE: &str = "44444444444444444444444444444444";

fn method_scripts() -> [(&'static str, Plan); 6] {
    [
        (
            "workspace.session.create",
            Plan::Respond(encode_canonical(&SessionCreateResponse::Ok(SID.to_owned())).into()),
        ),
        (
            "workspace.tab.create",
            Plan::Respond(
                encode_canonical(&TabCreateResponse::Error(WorkspaceError::UnknownSession)).into(),
            ),
        ),
        (
            "workspace.placement.attach",
            Plan::Respond(encode_canonical(&PlacementAttachResponse::Ok(PID.to_owned())).into()),
        ),
        (
            "workspace.placement.detach",
            Plan::Respond(encode_canonical(&PlacementDetachResponse::Ok).into()),
        ),
        (
            "instance.create",
            Plan::Respond(
                encode_canonical(&InstanceCreateResponse::Ok(INSTANCE.to_owned())).into(),
            ),
        ),
        (
            "instance.close",
            Plan::Respond(
                encode_canonical(&InstanceCloseResponse::Error(
                    InstanceError::UnknownInstance,
                ))
                .into(),
            ),
        ),
    ]
}

struct Requests {
    session: SessionCreateRequest,
    tab: TabCreateRequest,
    attach: PlacementAttachRequest,
    detach: PlacementDetachRequest,
    create: InstanceCreateRequest,
    close: InstanceCloseRequest,
}

fn requests() -> Requests {
    Requests {
        session: SessionCreateRequest {
            project: "proj".to_owned(),
            title: "build".to_owned(),
        },
        tab: TabCreateRequest {
            session: SID.to_owned(),
            title: "term".to_owned(),
        },
        attach: PlacementAttachRequest {
            tab: TID.to_owned(),
            instance: INSTANCE.to_owned(),
        },
        detach: PlacementDetachRequest {
            placement: PID.to_owned(),
        },
        create: InstanceCreateRequest {
            app: "dev.lattice.demo".to_owned(),
            project: "proj".to_owned(),
        },
        close: InstanceCloseRequest {
            iid: INSTANCE.to_owned(),
        },
    }
}

fn want_log(requests: &Requests) -> Vec<(String, Bytes)> {
    let mut wants: Vec<(String, Bytes)> = vec![
        (
            "workspace.session.create".to_owned(),
            encode_canonical(&requests.session).into(),
        ),
        (
            "workspace.tab.create".to_owned(),
            encode_canonical(&requests.tab).into(),
        ),
        (
            "workspace.placement.attach".to_owned(),
            encode_canonical(&requests.attach).into(),
        ),
        (
            "workspace.placement.detach".to_owned(),
            encode_canonical(&requests.detach).into(),
        ),
        (
            "instance.create".to_owned(),
            encode_canonical(&requests.create).into(),
        ),
        (
            "instance.close".to_owned(),
            encode_canonical(&requests.close).into(),
        ),
    ];
    wants.sort();
    wants
}

/// Starts the call, drives it to its outcome, and asserts it.
macro_rules! case {
    ($worker:expr, $platform:expr, $method:ident, $request:expr, $want:expr, $case:literal) => {{
        let (outcome, task) = $platform.$method($request);
        let result = finish($worker, outcome, task);
        assert_eq!(result, $want, "case={}", $case);
    }};
}

#[test]
fn workspace_methods_use_exact_names_and_types() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(worker_rpc, &method_scripts());
    let platform = PlatformRpc::new(deck);
    let requests = requests();

    case!(
        &mut worker,
        platform,
        session_create,
        requests.session.clone(),
        PlatformOutcome::Ok(SID.to_owned()),
        "session"
    );
    case!(
        &mut worker,
        platform,
        tab_create,
        requests.tab.clone(),
        PlatformOutcome::Rejected(WorkspaceError::UnknownSession),
        "tab"
    );
    case!(
        &mut worker,
        platform,
        placement_attach,
        requests.attach.clone(),
        PlatformOutcome::Ok(PID.to_owned()),
        "attach"
    );
    case!(
        &mut worker,
        platform,
        placement_detach,
        requests.detach.clone(),
        PlatformOutcome::Ok(()),
        "detach"
    );

    let mut logged = worker.logged();
    logged.sort();
    let wants: Vec<(String, Bytes)> = want_log(&requests)
        .into_iter()
        .filter(|(method, _)| method.starts_with("workspace."))
        .collect();
    assert_eq!(logged, wants, "case=exact-methods-and-canonical-bytes");
}

#[test]
fn instance_methods_use_exact_names_and_types() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(worker_rpc, &method_scripts());
    let platform = PlatformRpc::new(deck);
    let requests = requests();

    case!(
        &mut worker,
        platform,
        instance_create,
        requests.create.clone(),
        PlatformOutcome::Ok(INSTANCE.to_owned()),
        "create"
    );
    case!(
        &mut worker,
        platform,
        instance_close,
        requests.close.clone(),
        PlatformOutcome::Rejected(InstanceError::UnknownInstance),
        "close"
    );

    let mut logged = worker.logged();
    logged.sort();
    let wants: Vec<(String, Bytes)> = want_log(&requests)
        .into_iter()
        .filter(|(method, _)| method.starts_with("instance."))
        .collect();
    assert_eq!(logged, wants, "case=exact-methods-and-canonical-bytes");
}

#[test]
fn undecodable_response_is_malformed() {
    let (deck, worker_rpc) = memory_pair();
    // Unknown variant index: rejected by canonical decode.
    let garbage = Bytes::from(vec![0xff, 0xff, 0xff, 0xff]);
    let mut worker = Worker::new(worker_rpc, &[("instance.close", Plan::Respond(garbage))]);
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.instance_close(close_request());
    let result = finish(&mut worker, outcome, task);
    assert_eq!(result, PlatformOutcome::Malformed, "case=malformed");
}

#[test]
fn non_canonical_response_is_malformed() {
    let (deck, worker_rpc) = memory_pair();
    // A validly decoding response with trailing bytes rejects as malformed.
    let mut bytes = encode_canonical(&InstanceCloseResponse::Ok);
    bytes.push(0x00);
    let mut worker = Worker::new(
        worker_rpc,
        &[("instance.close", Plan::Respond(bytes.into()))],
    );
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.instance_close(close_request());
    let result = finish(&mut worker, outcome, task);
    assert_eq!(result, PlatformOutcome::Malformed, "case=trailing-bytes");
}

#[test]
fn reset_is_transport_never_malformed_or_typed() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(worker_rpc, &[("instance.close", Plan::Reset)]);
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.instance_close(close_request());
    let result = finish(&mut worker, outcome, task);
    assert_eq!(result, PlatformOutcome::Transport, "case=reset");
}

#[test]
fn unserved_method_is_transport() {
    let (deck, worker_rpc) = memory_pair();
    // No script: the router resets every method it does not serve (RPC-26).
    let mut worker = Worker::new(worker_rpc, &[]);
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.project_create(project_request());
    let result = finish(&mut worker, outcome, task);
    assert_eq!(result, PlatformOutcome::Transport, "case=unserved");
}

#[test]
fn dropped_task_resolves_receiver_as_closed() {
    let (deck, _worker_rpc) = memory_pair();
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.instance_close(close_request());
    // Dropping the task before it ever runs drops the reply sender.
    drop(task);
    let mut outcome = outcome;
    assert_eq!(
        try_outcome(&mut outcome),
        Some(PlatformOutcome::Transport),
        "case=dropped-task"
    );
}

#[test]
fn dropped_receiver_lets_the_task_finish_without_panic() {
    let (deck, worker_rpc) = memory_pair();
    let response = encode_canonical(&InstanceCloseResponse::Ok);
    let mut worker = Worker::new(
        worker_rpc,
        &[("instance.close", Plan::Respond(response.into()))],
    );
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.instance_close(close_request());
    drop(outcome);
    let mut tasks: Vec<Task> = vec![task];
    // The answered call's send-failure path completes the task silently.
    run_until("task-drained", || {
        worker.step();
        poll_tasks(&mut tasks);
        tasks.is_empty() && !worker.logged().is_empty()
    });
}

#[test]
fn silent_worker_leaves_the_call_pending_not_optimistic() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(worker_rpc, &[("instance.close", Plan::Silent)]);
    let platform = PlatformRpc::new(deck);
    let (outcome, task) = platform.instance_close(close_request());
    let mut tasks: Vec<Task> = vec![task];
    let mut outcome = outcome;
    let mut logged = Vec::new();
    run_until("request-sent", || {
        worker.step();
        poll_tasks(&mut tasks);
        logged = worker.logged();
        !logged.is_empty()
    });
    // Pump plenty more rounds: nothing ever resolves, nothing is optimistic.
    for _ in 0..200 {
        worker.step();
        poll_tasks(&mut tasks);
        std::thread::sleep(std::time::Duration::from_micros(100));
    }
    assert!(try_outcome(&mut outcome).is_none(), "case=pending");
    let want = encode_canonical(&close_request());
    assert_eq!(
        logged,
        vec![("instance.close".to_owned(), Bytes::from(want))],
        "case=request-reached-worker"
    );
}

const PRJ: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

#[test]
fn project_rename_and_remove_use_exact_names_and_types() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(
        worker_rpc,
        &[
            (
                "project.rename",
                Plan::Respond(encode_canonical(&ProjectRenameResponse::Ok).into()),
            ),
            (
                "project.remove",
                Plan::Respond(
                    encode_canonical(&ProjectRemoveResponse::Error(ProjectError::HasSessions))
                        .into(),
                ),
            ),
        ],
    );
    let platform = PlatformRpc::new(deck);
    let rename = ProjectRenameRequest {
        project: PRJ.to_owned(),
        name: "Renamed".to_owned(),
    };
    let remove = ProjectRemoveRequest {
        project: PRJ.to_owned(),
    };

    case!(
        &mut worker,
        platform,
        project_rename,
        rename.clone(),
        PlatformOutcome::Ok(()),
        "project-rename-ok"
    );
    case!(
        &mut worker,
        platform,
        project_remove,
        remove.clone(),
        PlatformOutcome::Rejected(ProjectError::HasSessions),
        "project-remove-has-sessions"
    );

    let mut logged = worker.logged();
    logged.sort();
    let mut wants = vec![
        (
            "project.rename".to_owned(),
            Bytes::from(encode_canonical(&rename)),
        ),
        (
            "project.remove".to_owned(),
            Bytes::from(encode_canonical(&remove)),
        ),
    ];
    wants.sort();
    assert_eq!(logged, wants, "case=project-action-exact-bytes");
}

#[test]
fn workspace_rename_uses_exact_names_and_types() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(
        worker_rpc,
        &[
            (
                "workspace.session.rename",
                Plan::Respond(encode_canonical(&SessionRenameResponse::Ok).into()),
            ),
            (
                "workspace.tab.rename",
                Plan::Respond(
                    encode_canonical(&TabRenameResponse::Error(WorkspaceError::BoundsExceeded))
                        .into(),
                ),
            ),
        ],
    );
    let platform = PlatformRpc::new(deck);
    let session_rename = SessionRenameRequest {
        session: SID.to_owned(),
        title: "Build".to_owned(),
    };
    let tab_rename = TabRenameRequest {
        tab: TID.to_owned(),
        title: "Logs".to_owned(),
    };

    case!(
        &mut worker,
        platform,
        session_rename,
        session_rename.clone(),
        PlatformOutcome::Ok(()),
        "session-rename-ok"
    );
    case!(
        &mut worker,
        platform,
        tab_rename,
        tab_rename.clone(),
        PlatformOutcome::Rejected(WorkspaceError::BoundsExceeded),
        "tab-rename-bounds"
    );

    let mut logged = worker.logged();
    logged.sort();
    let mut wants = vec![
        (
            "workspace.session.rename".to_owned(),
            Bytes::from(encode_canonical(&session_rename)),
        ),
        (
            "workspace.tab.rename".to_owned(),
            Bytes::from(encode_canonical(&tab_rename)),
        ),
    ];
    wants.sort();
    assert_eq!(logged, wants, "case=workspace-rename-exact-bytes");
}

#[test]
fn workspace_kill_and_close_use_exact_names_and_types() {
    let (deck, worker_rpc) = memory_pair();
    let mut worker = Worker::new(
        worker_rpc,
        &[
            (
                "workspace.session.kill",
                Plan::Respond(
                    encode_canonical(&SessionKillResponse::Error(WorkspaceError::UnknownSession))
                        .into(),
                ),
            ),
            (
                "workspace.tab.close",
                Plan::Respond(encode_canonical(&TabCloseResponse::Ok).into()),
            ),
        ],
    );
    let platform = PlatformRpc::new(deck);
    let session_kill = SessionKillRequest {
        session: SID.to_owned(),
    };
    let tab_close = TabCloseRequest {
        tab: TID.to_owned(),
    };

    case!(
        &mut worker,
        platform,
        session_kill,
        session_kill.clone(),
        PlatformOutcome::Rejected(WorkspaceError::UnknownSession),
        "session-kill-unknown"
    );
    case!(
        &mut worker,
        platform,
        tab_close,
        tab_close.clone(),
        PlatformOutcome::Ok(()),
        "tab-close-ok"
    );

    let mut logged = worker.logged();
    logged.sort();
    let mut wants = vec![
        (
            "workspace.session.kill".to_owned(),
            Bytes::from(encode_canonical(&session_kill)),
        ),
        (
            "workspace.tab.close".to_owned(),
            Bytes::from(encode_canonical(&tab_close)),
        ),
    ];
    wants.sort();
    assert_eq!(logged, wants, "case=workspace-destructive-exact-bytes");
}

#[test]
fn workspace_tab_kill_uses_the_exact_name_and_types() {
    let (deck, worker_rpc) = memory_pair();
    let ok = Plan::Respond(encode_canonical(&TabKillResponse::Ok).into());
    let mut worker = Worker::new(worker_rpc, &[("workspace.tab.kill", ok)]);
    let platform = PlatformRpc::new(deck);
    let tab_kill = TabKillRequest {
        tab: TID.to_owned(),
    };

    case!(
        &mut worker,
        platform,
        tab_kill,
        tab_kill.clone(),
        PlatformOutcome::Ok(()),
        "tab-kill-ok"
    );

    let want = vec![(
        "workspace.tab.kill".to_owned(),
        Bytes::from(encode_canonical(&tab_kill)),
    )];
    assert_eq!(worker.logged(), want, "case=workspace-tab-kill-exact-bytes");
}
