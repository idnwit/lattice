//! Deck session against a scripted worker: a raw sync owner whose directory,
//! state commits, and intent answers each test controls.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::rc::Rc;

use bytes::Bytes;
use common::{
    Deck, FIXTURE_PROJECT, IID, Task, demo_session, directory, empty_projects, empty_workspace,
    iid, memory_pair, notice_of, object, placement_content, poll_tasks, press, projects, record,
    replicated_demo_session, run_until, shown_count, submit, workspace,
};
use lattice_deck_model::{
    LinkState, NoticeKind, PlacementContent, ProjectTree, ProjectTreeRow, WorkerConfig, WorkerId,
};
use lattice_deck_session::{
    DECK_CHANNEL_STREAMS_MAX, DECK_INTENT_PENDING_BYTES, DECK_INTENT_PENDING_LEN, INTENT_APP_ERROR,
    INTENT_QUEUE_FULL, INTENT_RESET, InputOutcome,
};
use lattice_demo_common::{KEY_INCREMENT, KEY_NOTE_INPUT};
use lattice_demo_package::{APP_ID, demo_registry};
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Channel, INTENT_CHANNEL_ID, Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path};
use lattice_wasm_runtime::{IntentFrame, IntentReply, IntentResult, encode_intent_result};
use lattice_workspace::{
    INSTANCES_STREAM, PROJECTS_STREAM, WORKSPACE_STREAM, instance_state_stream_name,
    instances_registry_v1, projects_registry_v1, workspace_registry_v1,
};
use tokio::sync::{mpsc, oneshot};

type Reply = oneshot::Sender<Option<IntentResult>>;

fn demo_state(count: f64, note: &str) -> Node {
    object(
        "demo_state",
        &[
            ("count", Node::number(count).expect("finite")),
            ("note", Node::string(note)),
        ],
    )
}

fn root_set(node: Node) -> Batch {
    Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(node))])
}

fn platform_owner(
    initial_directory: Node,
    initial_workspace: Node,
    initial_projects: Node,
) -> Owner {
    let mut owner = Owner::new();
    owner
        .register_stream(StreamSpec::memory(
            INSTANCES_STREAM,
            1,
            1,
            initial_directory,
            instances_registry_v1(),
        ))
        .expect("directory stream");
    owner
        .register_stream(StreamSpec::memory(
            instance_state_stream_name(&iid()),
            1,
            1,
            demo_state(0.0, ""),
            demo_registry(),
        ))
        .expect("state stream");
    owner
        .register_stream(StreamSpec::memory(
            WORKSPACE_STREAM,
            1,
            1,
            initial_workspace,
            workspace_registry_v1(),
        ))
        .expect("workspace stream");
    owner
        .register_stream(StreamSpec::memory(
            PROJECTS_STREAM,
            1,
            1,
            initial_projects,
            projects_registry_v1(),
        ))
        .expect("projects stream");
    owner
}

/// Raw worker side: one owner with `/instances`, `/workspace`, `/projects`,
/// and the demo state stream.
struct Worker {
    owner: Owner,
    router: OwnerRouter,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming_tx: mpsc::Sender<Incoming<MemorySendStream, MemoryRecvStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    calls: mpsc::Receiver<(String, Reply)>,
    /// Where intent channel frames join the one-shot calls.
    calls_tx: mpsc::Sender<(String, Reply)>,
    routed_outputs: usize,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, initial_directory: Node) -> Self {
        Self::with_platform(rpc, initial_directory, workspace(), projects())
    }

    fn with_platform(
        rpc: RpcConn<MemoryConn>,
        initial_directory: Node,
        initial_workspace: Node,
        initial_projects: Node,
    ) -> Self {
        let owner = platform_owner(initial_directory, initial_workspace, initial_projects);
        let (calls_tx, calls) = mpsc::channel(64);
        let mut methods = MethodRouter::new();
        let one_shot = calls_tx.clone();
        methods.register_unary_prefix("app", move |method: String, _payload: Bytes| {
            let calls_tx = one_shot.clone();
            async move {
                let (reply, answer) = oneshot::channel();
                calls_tx.send((method.clone(), reply)).await.expect("calls");
                match answer.await {
                    Ok(Some(result)) => Ok(Bytes::from(encode_intent_result(&result))),
                    _ => Err(RpcError::UnknownMethod(method)),
                }
            }
        });
        let (incoming_tx, incoming) = mpsc::channel(16);
        let mut worker = Self {
            owner,
            router: OwnerRouter::new(),
            methods: Rc::new(methods),
            incoming_tx,
            incoming,
            calls,
            calls_tx,
            routed_outputs: 0,
            tasks: Vec::new(),
        };
        worker.attach(rpc);
        worker
    }

    /// Serves one new deck connection with the same owner state.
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
                Incoming::Channel(channel) if channel.channel_id() == INTENT_CHANNEL_ID => {
                    self.tasks
                        .push(Box::pin(serve_intents(channel, self.calls_tx.clone())));
                }
                Incoming::Channel(channel) => {
                    let driver = self
                        .router
                        .accept_channel(&mut self.owner, channel)
                        .expect("sync channel");
                    self.tasks.push(Box::pin(async move {
                        drop(driver.serve().await);
                    }));
                }
            }
        }
        self.routed_outputs = self.routed_outputs.saturating_add(
            self.router
                .pump(&mut self.owner)
                .expect("owner pump")
                .outputs,
        );
    }

    fn set_directory(&mut self, root: Node) {
        self.owner
            .apply(INSTANCES_STREAM, &root_set(root))
            .expect("directory commit");
    }

    fn set_workspace(&mut self, root: Node) {
        self.owner
            .apply(WORKSPACE_STREAM, &root_set(root))
            .expect("workspace commit");
    }

    fn set_projects(&mut self, root: Node) {
        self.owner
            .apply(PROJECTS_STREAM, &root_set(root))
            .expect("projects commit");
    }

    /// WH-43: the worker retires the state stream; its channels reset.
    fn remove_state(&mut self) {
        assert!(
            self.owner
                .remove_stream(&instance_state_stream_name(&iid())),
            "case=stream-removed"
        );
    }

    /// A restarted instance registers a fresh incarnation of its stream.
    fn register_state(&mut self, incarnation: u64, count: f64) {
        self.owner
            .register_stream(StreamSpec::memory(
                instance_state_stream_name(&iid()),
                incarnation,
                1,
                demo_state(count, ""),
                demo_registry(),
            ))
            .expect("state stream");
    }

    fn set_state(&mut self, count: f64) {
        self.owner
            .apply(
                &instance_state_stream_name(&iid()),
                &root_set(demo_state(count, "")),
            )
            .expect("state commit");
    }
}

/// Serves an intent channel like the calls: each frame joins `calls`, and
/// replies leave in frame order.
async fn serve_intents(
    channel: Channel<MemorySendStream, MemoryRecvStream>,
    calls: mpsc::Sender<(String, Reply)>,
) {
    let (mut writer, mut reader) = channel.split();
    let (answers, mut pending) = mpsc::channel(64);
    let read = async move {
        while let Ok(Some(frame)) = reader.read_postcard::<IntentFrame>().await {
            let (reply, answer) = oneshot::channel();
            answers.send(answer).await.expect("answers");
            let call = (frame.method().to_owned(), reply);
            calls.send(call).await.expect("calls");
        }
    };
    let write = async move {
        while let Some(answer) = pending.recv().await {
            let reply = match answer.await {
                Ok(Some(result)) => IntentReply::Served(encode_intent_result(&result)),
                _ => IntentReply::Unserved,
            };
            if writer.write_postcard(&reply).await.is_err() {
                return;
            }
        }
    };
    tokio::join!(read, write);
}

struct World {
    deck: Deck,
    deck_rpc: RpcConn<MemoryConn>,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new(initial_directory: Node) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        Self {
            deck: demo_session(deck_rpc),
            deck_rpc: probe,
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc, initial_directory),
        }
    }

    fn replicated_platform(
        initial_directory: Node,
        initial_workspace: Node,
        initial_projects: Node,
    ) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        Self {
            deck: replicated_demo_session(deck_rpc),
            deck_rpc: probe,
            deck_tasks: Vec::new(),
            worker: Worker::with_platform(
                worker_rpc,
                initial_directory,
                initial_workspace,
                initial_projects,
            ),
        }
    }

    fn replicated_running() -> Self {
        Self::replicated_platform(
            directory(&[(IID, record(APP_ID, "running"))]),
            workspace(),
            projects(),
        )
    }

    fn running() -> Self {
        Self::new(directory(&[(IID, record(APP_ID, "running"))]))
    }

    /// Closes the connection and rebinds the deck on a new one to the same
    /// worker state.
    fn rebind(&mut self) {
        self.deck_rpc.close(CloseReason::Done);
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        self.worker.attach(worker_rpc);
        self.deck.rebind(deck_rpc);
        self.deck_rpc = probe;
    }

    fn step(&mut self) {
        self.worker.step();
        for task in self.deck.take_tasks() {
            self.deck_tasks.push(task);
        }
        poll_tasks(&mut self.deck_tasks);
        self.deck.pump();
    }

    fn until(&mut self, case: &str, mut done: impl FnMut(&mut Self) -> bool) {
        run_until(case, || {
            self.step();
            done(self)
        });
    }

    fn shown(&mut self, want: &str) {
        let want = want.to_owned();
        self.until(&want.clone(), |world| {
            shown_count(&world.deck).as_deref() == Some(want.as_str())
        });
    }

    /// Waits for the next intent call at the worker.
    fn next_call(&mut self) -> (String, Reply) {
        let mut call = None;
        self.until("next-call", |world| {
            call = world.worker.calls.try_recv().ok();
            call.is_some()
        });
        call.expect("call arrived")
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            self.step();
        }
    }
}

fn project_tree(world: &World) -> ProjectTree {
    let worker = WorkerId::new("worker-a").expect("worker id");
    world
        .deck
        .model()
        .project_tree(&worker)
        .expect("session worker")
}

fn project_tree_is_known_fixture(world: &World) -> bool {
    let tree = project_tree(world);
    let Some(ProjectTreeRow::Known(row)) = tree.rows().first() else {
        return false;
    };
    row.id() == FIXTURE_PROJECT
        && row.name() == "Demo project"
        && row.folder() == "/work/demo"
        && row.sessions().len() == 1
        && row.sessions()[0].id() == "session-1"
}

#[test]
fn initial_platform_subscriptions_ingest_workspace_and_projects() {
    let mut world = World::replicated_running();

    world.until("initial-platform-state", |world| {
        !world.deck.frame().workspace().sessions().is_empty()
            && project_tree_is_known_fixture(world)
    });

    let tree = project_tree(&world);
    assert_eq!(tree.rows().len(), 1, "case=one-project");
    assert!(matches!(tree.rows()[0], ProjectTreeRow::Known(_)));
    world.until("workspace-attached", |world| world.deck.is_attached(&iid()));
}

#[test]
fn session_input_routes_against_its_own_worker_when_another_is_active() {
    let mut world = World::running();
    world.shown("Count: 0");
    let other = WorkerId::new("worker-b").expect("valid worker id");
    world.deck.model.upsert_worker(WorkerConfig::new(
        other.clone(),
        "build-02",
        LinkState::Offline {
            code: "reliable.unreachable",
        },
    ));
    world
        .deck
        .model
        .select_worker(&other)
        .expect("known worker selects");
    let outcome = world
        .deck
        .input(press(KEY_INCREMENT))
        .expect("session input routes against its own worker");
    assert_eq!(
        outcome,
        InputOutcome::Viewer {
            queued: 1,
            refused: 0
        },
        "case=queued"
    );
    let (method, reply) = world.next_call();
    assert_eq!(
        method,
        format!("app.{APP_ID}.{IID}.increment"),
        "case=method"
    );
    reply.send(Some(IntentResult::Ok)).expect("answer");
    world.settle();
}

#[test]
fn a_workspace_delta_marks_attachments_stale() {
    let mut world = World::replicated_platform(
        directory(&[(IID, record(APP_ID, "running"))]),
        empty_workspace(),
        projects(),
    );
    world.settle();
    assert!(!world.deck.is_attached(&iid()), "case=empty-workspace");

    world.worker.set_workspace(workspace());

    world.until("workspace-driven-attachment", |world| {
        world.deck.is_attached(&iid())
    });
}

#[test]
fn a_projects_delta_replaces_the_project_tree_projection() {
    let mut world = World::replicated_running();
    world.until("initial-projects", |world| {
        project_tree_is_known_fixture(world)
    });

    world.worker.set_projects(empty_projects());

    world.until("project-fallback", |world| {
        let tree = project_tree(world);
        matches!(tree.rows().first(), Some(ProjectTreeRow::Unknown(row)) if row.id() == FIXTURE_PROJECT)
    });
    let tree = project_tree(&world);
    assert_eq!(tree.rows()[0].sessions()[0].id(), "session-1");
}

#[test]
fn rebind_reopens_platform_streams_and_resumes_retained_replicas() {
    let mut world = World::replicated_running();
    world.until("initial-projects", |world| {
        project_tree_is_known_fixture(world)
    });
    world.worker.set_projects(empty_projects());
    world.until("project-fallback", |world| {
        matches!(
            project_tree(world).rows().first(),
            Some(ProjectTreeRow::Unknown(_))
        )
    });
    // SP-10 answers every `last_seq = 0` with a snapshot, so advance every
    // stream once; a caught-up rebind then proves nonzero watermark resume.
    world
        .worker
        .set_directory(directory(&[(IID, record(APP_ID, "running"))]));
    world.worker.set_workspace(workspace());
    world.worker.set_state(1.0);
    world.settle();
    let before_tree = project_tree(&world);
    let before_outputs = world.worker.routed_outputs;

    world.rebind();
    world.until("rebound-links", |world| {
        world.worker.router.channel_count() == 4
    });
    world.settle();

    assert_eq!(
        world.worker.routed_outputs, before_outputs,
        "case=caught-up-resume-emits-no-snapshot"
    );
    assert_eq!(project_tree(&world), before_tree, "case=retained-state");
    assert_eq!(
        world.worker.router.channel_count(),
        4,
        "case=directory-workspace-projects-and-state-links"
    );
    assert!(world.deck.is_attached(&iid()), "case=attachment-retained");
}

#[test]
fn bridge_reloads_after_a_delta() {
    let mut world = World::running();
    world.shown("Count: 0");
    world.worker.set_state(5.0);
    world.shown("Count: 5");
}

#[test]
fn directory_add_and_remove_attach_and_drop_bridges() {
    let mut world = World::new(directory(&[]));
    world.settle();
    assert!(!world.deck.is_attached(&iid()), "case=empty");
    assert_eq!(
        placement_content(&world.deck),
        PlacementContent::AbsentInstance,
        "case=absent-before"
    );
    world
        .worker
        .set_directory(directory(&[(IID, record(APP_ID, "running"))]));
    world.shown("Count: 0");
    assert!(world.deck.is_attached(&iid()), "case=attached");
    assert_eq!(world.worker.router.channel_count(), 2, "case=two-links");
    world.worker.set_directory(directory(&[]));
    world.until("detached", |world| !world.deck.is_attached(&iid()));
    assert_eq!(
        placement_content(&world.deck),
        PlacementContent::AbsentInstance,
        "case=absent-after"
    );
    // WS-47: the dropped state link ends its channel at the worker too.
    world.until("state-channel-closed", |world| {
        world.worker.router.channel_count() == 1
    });
}

#[test]
fn unknown_app_shows_the_unavailable_placeholder() {
    let mut world = World::new(directory(&[(IID, record("dev.lattice.other", "running"))]));
    world.until("unavailable", |world| {
        matches!(
            placement_content(&world.deck),
            PlacementContent::Unavailable { .. }
        )
    });
    assert!(!world.deck.is_attached(&iid()), "case=no-bridge");
}

#[test]
fn the_pending_bound_is_refused_with_a_notice_wh_47_wh_48() {
    let mut world = World::running();
    world.shown("Count: 0");
    for n in 0..DECK_INTENT_PENDING_LEN {
        let got = world.deck.input(press(KEY_INCREMENT)).expect("sent");
        assert_eq!(
            got,
            InputOutcome::Viewer {
                queued: 1,
                refused: 0
            },
            "case=sent-{n}"
        );
    }
    let over = world.deck.input(press(KEY_INCREMENT)).expect("handled");
    assert_eq!(
        over,
        InputOutcome::Viewer {
            queued: 0,
            refused: 1
        },
        "case=overflow"
    );
    let notice = notice_of(&world.deck).expect("overflow notice");
    assert_eq!(
        notice.kind(),
        NoticeKind::Refused {
            code: INTENT_QUEUE_FULL
        }
    );
    assert_eq!(notice.labels(), ["increment"], "case=label");
    let absent = world
        .deck
        .input(press("demo.no-such-key"))
        .expect_err("absent key");
    assert_eq!(absent.code(), "deck.input_absent_target", "case=route-code");
}

/// The fixture instance beside `others` live instances that each hold a
/// viewer, and so a state channel, without a placement (ID-14).
fn crowded(others: usize) -> Node {
    let mut extension = record(APP_ID, "running");
    if let Node::Object(object) = &mut extension {
        let points = Node::List(vec![Node::string("slot")]);
        object.fields.insert("extension_points".to_owned(), points);
    }
    let ids: Vec<String> = (1..=others).map(|n| format!("{n:032x}")).collect();
    let mut records = vec![(IID, record(APP_ID, "running"))];
    records.extend(ids.iter().map(|id| (id.as_str(), extension.clone())));
    directory(&records)
}

#[test]
fn a_full_stream_budget_refuses_intents_instead_of_queueing_wh_121() {
    // Three platform streams and one state stream per instance fill it.
    let others = DECK_CHANNEL_STREAMS_MAX - 4;
    let mut world = World::new(crowded(others));
    world.shown("Count: 0");
    world.settle();
    let got = world.deck.input(press(KEY_INCREMENT)).expect("handled");
    let refused = InputOutcome::Viewer {
        queued: 0,
        refused: 1,
    };
    assert_eq!(got, refused, "case=no-stream-left");
    let notice = notice_of(&world.deck).expect("refusal notice");
    let want = NoticeKind::Refused {
        code: INTENT_QUEUE_FULL,
    };
    assert_eq!(notice.kind(), want, "case=code");
    // One instance fewer leaves a stream for the channel.
    world.worker.set_directory(crowded(others - 1));
    world.settle();
    let got = world.deck.input(press(KEY_INCREMENT)).expect("handled");
    let sent = InputOutcome::Viewer {
        queued: 1,
        refused: 0,
    };
    assert_eq!(got, sent, "case=room-again");
}

#[test]
fn large_intents_meet_the_byte_bound_before_the_count_bound_wh_47() {
    let mut world = World::running();
    world.shown("Count: 0");
    let text = "x".repeat(1_000);
    let mut sent = 0;
    while world
        .deck
        .input(submit(KEY_NOTE_INPUT, &text))
        .expect("handled")
        == (InputOutcome::Viewer {
            queued: 1,
            refused: 0,
        })
    {
        sent += 1;
        assert!(sent < DECK_INTENT_PENDING_LEN, "case=count-bound-first");
    }
    assert!(sent * text.len() <= DECK_INTENT_PENDING_BYTES, "case=under");
    assert!(
        (sent + 1) * (text.len() + 100) > DECK_INTENT_PENDING_BYTES,
        "case=not-early sent={sent}"
    );
}

#[test]
fn intent_error_and_reset_become_notices_without_state_change() {
    let mut world = World::running();
    world.shown("Count: 0");
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    let (method, reply) = world.next_call();
    assert_eq!(
        method,
        format!("app.{APP_ID}.{IID}.increment"),
        "case=method"
    );
    reply
        .send(Some(IntentResult::Error("nope".to_owned())))
        .expect("answer");
    world.until("app-error", |world| notice_of(&world.deck).is_some());
    let notice = notice_of(&world.deck).expect("notice");
    assert_eq!(
        notice.kind(),
        NoticeKind::Refused {
            code: INTENT_APP_ERROR
        }
    );
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    let (_, reply) = world.next_call();
    drop(reply.send(None));
    world.until("reset", |world| {
        notice_of(&world.deck).is_some_and(|notice| notice.count() == 2)
    });
    let notice = notice_of(&world.deck).expect("notice");
    assert_eq!(notice.kind(), NoticeKind::Refused { code: INTENT_RESET });
    assert_eq!(notice.labels(), ["increment", "increment"], "case=labels");
    assert_eq!(
        shown_count(&world.deck).as_deref(),
        Some("Count: 0"),
        "case=unchanged"
    );
}

#[test]
fn intent_result_before_delta_is_handled() {
    let mut world = World::running();
    world.shown("Count: 0");
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    let (_, reply) = world.next_call();
    reply.send(Some(IntentResult::Ok)).expect("answer");
    // WH-45: the next intent goes out without waiting for the delta.
    let (_, second) = world.next_call();
    // No optimistic update: shown state still waits for the replica.
    assert_eq!(
        shown_count(&world.deck).as_deref(),
        Some("Count: 0"),
        "case=no-optimism"
    );
    assert!(notice_of(&world.deck).is_none(), "case=no-notice");
    world.worker.set_state(1.0);
    world.shown("Count: 1");
    second.send(Some(IntentResult::Ok)).expect("answer");
    world.settle();
    assert!(notice_of(&world.deck).is_none(), "case=still-no-notice");
}

#[test]
fn instance_restarted_under_the_same_iid_shows_the_new_state() {
    let mut world = World::running();
    world.worker.set_state(5.0);
    world.shown("Count: 5");
    world.worker.remove_state();
    world
        .worker
        .set_directory(directory(&[(IID, record(APP_ID, "failed"))]));
    world.settle();
    world.worker.register_state(2, 7.0);
    world
        .worker
        .set_directory(directory(&[(IID, record(APP_ID, "running"))]));
    world.shown("Count: 7");
}

#[test]
fn closed_state_link_of_a_live_instance_resubscribes() {
    let mut world = World::running();
    world.shown("Count: 0");
    world.worker.remove_state();
    world.worker.register_state(2, 9.0);
    world.shown("Count: 9");
}

#[test]
fn intents_leave_without_waiting_and_unanswered_ones_are_reset_on_rebind_wh_46() {
    let mut world = World::running();
    world.shown("Count: 0");
    for _ in 0..3 {
        world.deck.input(press(KEY_INCREMENT)).expect("press");
    }
    // Every intent arrives while none is answered.
    let held: Vec<_> = (0..3).map(|_| world.next_call()).collect();
    assert!(notice_of(&world.deck).is_none(), "case=no-notice");
    world.rebind();
    // RC-10, WH-112: each unanswered intent is reported, none is sent again.
    let notice = notice_of(&world.deck).expect("notice");
    assert_eq!(notice.kind(), NoticeKind::Refused { code: INTENT_RESET });
    assert_eq!(notice.count(), 3, "case=all-reported");
    drop(held);
    world.settle();
    assert!(world.worker.calls.try_recv().is_err(), "case=never-resent");
}
