//! The R6 creation sequencer against a scripted worker: ordering,
//! confirmation gating through the real `/instances` and `/workspace`
//! replicas, typed rejection cleanup, unknown-outcome conservatism,
//! rebind failure, bounds, and the absence of optimistic mutation.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use bytes::Bytes;
use common::{
    Deck, FIXTURE_PROJECT, Task, directory, memory_pair, object, poll_tasks, projects, record,
    run_until,
};
use lattice_deck_session::{
    CompileViewer, CreateError, CreateId, CreatePhase, CreateRequest, CreateStartError,
    CreateState, CreateTarget, DeckPackages, FetchTimer, MAX_ACTIVE_CREATES, MAX_TERMINAL_CREATES,
    ViewerPackages,
};
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path};
use lattice_workspace::{
    IDIR_MAX_APP_BYTES, INSTANCES_STREAM, InstanceCloseResponse, InstanceCreateRequest,
    InstanceCreateResponse, InstanceError, PROJECTS_STREAM, PlacementAttachResponse,
    TabCreateResponse, WORKSPACE_STREAM, WSPC_MAX_ID_BYTES, WSPC_MAX_TITLE_BYTES, WorkspaceError,
    decode_canonical, encode_canonical, instances_registry_v1, projects_registry_v1,
    workspace_registry_v1,
};
use tokio::sync::mpsc;

/// The instance id the scripted worker answers for `instance.create`.
const NEW_IID: &str = "11111111111111111111111111111111";
/// The tab id it answers for `workspace.tab.create`.
const NEW_TAB: &str = "tab-new";
/// The placement id it answers for `workspace.placement.attach`.
const NEW_PLACEMENT: &str = "placement-new";
const SESSION: &str = "session-1";
const TAB: &str = "tab-1";

#[expect(
    clippy::disallowed_types,
    reason = "deterministic test fake worker script queue"
)]
type PlanQueue = Arc<std::sync::Mutex<VecDeque<Plan>>>;

/// What one scripted method answers.
#[derive(Clone)]
enum Plan {
    /// Canonical `ok` bytes of the method's response type.
    Ok(Bytes),
    /// Canonical typed-error bytes.
    Reject(Bytes),
    /// Bytes that never decode canonically.
    Malformed,
    /// The call resets without a response frame.
    Reset,
    /// The call never answers.
    Silent,
    /// The call takes the next answer of a scripted queue.
    Sequence(PlanQueue),
}

impl Plan {
    #[expect(
        clippy::disallowed_types,
        reason = "deterministic test fake worker script queue"
    )]
    fn sequence(plans: Vec<Self>) -> Self {
        Self::Sequence(Arc::new(std::sync::Mutex::new(plans.into())))
    }

    fn resolve(&self) -> Self {
        match self {
            Self::Sequence(queue) => {
                let next = queue
                    .lock()
                    .expect("script queue lock")
                    .pop_front()
                    .unwrap_or(Self::Silent);
                next.resolve()
            }
            other => other.clone(),
        }
    }

    fn bytes(&self, method: &str) -> Result<Bytes, RpcError> {
        match self {
            Self::Ok(bytes) | Self::Reject(bytes) => Ok(bytes.clone()),
            Self::Malformed => Ok(Bytes::from_static(&[0xff, 0xff, 0xff])),
            Self::Reset | Self::Silent | Self::Sequence(_) => {
                Err(RpcError::UnknownMethod(method.to_owned()))
            }
        }
    }
}

type Log = (String, Bytes);

struct Worker {
    owner: Owner,
    router: OwnerRouter,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming_tx: mpsc::Sender<Incoming<MemorySendStream, MemoryRecvStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    log: mpsc::Receiver<Log>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, scripts: &[(&'static str, Plan)]) -> Self {
        let mut owner = Owner::new();
        for (stream, registry) in [
            (INSTANCES_STREAM, instances_registry_v1()),
            (WORKSPACE_STREAM, workspace_registry_v1()),
            (PROJECTS_STREAM, projects_registry_v1()),
        ] {
            owner
                .register_stream(StreamSpec::memory(stream, 1, 1, initial(stream), registry))
                .expect("stream");
        }
        let (log_tx, log) = mpsc::channel(64);
        let mut methods = MethodRouter::new();
        for (method, plan) in scripts {
            let log_tx = log_tx.clone();
            let plan = plan.clone();
            let name = (*method).to_owned();
            methods.register_unary(method, move |payload: Bytes| {
                let log_tx = log_tx.clone();
                let plan = plan.resolve();
                let name = name.clone();
                async move {
                    log_tx.send((name.clone(), payload)).await.expect("log");
                    if matches!(plan, Plan::Silent) {
                        std::future::pending::<()>().await;
                    }
                    plan.bytes(&name)
                }
            });
        }
        let (incoming_tx, incoming) = mpsc::channel(16);
        let mut worker = Self {
            owner,
            router: OwnerRouter::new(),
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
        let _outputs = self.router.pump(&mut self.owner).expect("owner pump");
    }

    fn logged(&mut self) -> Vec<Log> {
        let mut logged = Vec::new();
        while let Ok(entry) = self.log.try_recv() {
            logged.push(entry);
        }
        logged
    }

    fn commit(&mut self, stream: &str, root: Node) {
        self.owner.apply(stream, &root_set(root)).expect("commit");
    }
}

fn root_set(node: Node) -> Batch {
    Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(node))])
}

fn initial(stream: &str) -> Node {
    match stream {
        INSTANCES_STREAM => directory(&[]),
        WORKSPACE_STREAM => workspace_one_tab(),
        _ => projects(),
    }
}

/// One pane-mode directory record of the demo app.
fn pane_record() -> Node {
    record("dev.lattice.demo", "running")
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

fn tab(id: &str, placements: Vec<Node>) -> Node {
    object(
        "tab",
        &[
            ("id", Node::string(id)),
            ("title", Node::string("Tab")),
            ("placements", Node::List(placements)),
        ],
    )
}

fn workspace_with_tabs(tabs: Vec<Node>) -> Node {
    let session = object(
        "session",
        &[
            ("id", Node::string(SESSION)),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Session")),
            ("tabs", Node::List(tabs)),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

fn workspace_one_tab() -> Node {
    workspace_with_tabs(vec![tab(TAB, vec![])])
}

fn no_compile() -> CompileViewer {
    Arc::new(|_, _, _| None)
}

fn no_deadline() -> FetchTimer {
    Box::new(|_| Box::pin(std::future::pending()))
}

struct World {
    deck: Deck,
    deck_rpc: RpcConn<MemoryConn>,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new(scripts: &[(&'static str, Plan)]) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        let viewers = ViewerPackages::new(no_compile(), no_deadline(), DeckPackages::new(&[]));
        let deck = Deck::replicated(deck_rpc, viewers);
        Self {
            deck,
            deck_rpc: probe,
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc, scripts),
        }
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

    /// Waits for the next call of `method` at the worker and returns its
    /// decoded request.
    fn next_call<T>(&mut self, method: &str) -> T
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        let mut found = None;
        self.until("next-call", |world| {
            found = world
                .worker
                .logged()
                .into_iter()
                .find(|(name, _)| name == method)
                .map(|(_, bytes)| bytes);
            found.is_some()
        });
        decode_canonical(&found.expect("call logged")).expect("canonical request")
    }

    /// Asserts no call of `method` arrives within a fixed number of rounds.
    fn assert_no_call(&mut self, method: &str) {
        for _ in 0..200 {
            self.step();
            for (name, _) in self.worker.logged() {
                assert_ne!(name, method, "case=unexpected-call");
            }
        }
    }

    fn rebind(&mut self) {
        self.deck_rpc.close(CloseReason::Done);
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        self.worker.attach(worker_rpc);
        self.deck.rebind(deck_rpc);
        self.deck_rpc = probe;
    }

    fn state(&self, id: CreateId) -> CreateState {
        self.deck.session.create_state(id).expect("sequence known")
    }

    fn create(&mut self, target: CreateTarget) -> CreateId {
        let request =
            CreateRequest::new("dev.lattice.demo", FIXTURE_PROJECT, target).expect("request");
        self.deck.session.create_instance(request).expect("start")
    }

    /// The worker applies its half of `instance.create`: the record.
    fn confirm_instance(&mut self) {
        self.worker
            .commit(INSTANCES_STREAM, directory(&[(NEW_IID, pane_record())]));
    }

    fn confirm_tab(&mut self) {
        self.worker.commit(
            WORKSPACE_STREAM,
            workspace_with_tabs(vec![tab(TAB, vec![]), tab(NEW_TAB, vec![])]),
        );
    }

    fn confirm_placement(&mut self, in_tab: &str) {
        let placements = vec![placement(NEW_PLACEMENT, NEW_IID)];
        let (first, second) = if in_tab == TAB {
            (tab(TAB, placements), tab(NEW_TAB, vec![]))
        } else {
            (tab(TAB, vec![]), tab(NEW_TAB, placements))
        };
        self.worker
            .commit(WORKSPACE_STREAM, workspace_with_tabs(vec![first, second]));
    }
}

fn existing_tab() -> CreateTarget {
    CreateTarget::existing_tab(TAB).expect("existing tab target")
}

fn new_tab() -> CreateTarget {
    CreateTarget::new_tab(SESSION, "New").expect("new tab target")
}

fn accept_all() -> Vec<(&'static str, Plan)> {
    vec![
        (
            "instance.create",
            Plan::Ok(Bytes::from(encode_canonical(&InstanceCreateResponse::Ok(
                NEW_IID.to_owned(),
            )))),
        ),
        (
            "workspace.tab.create",
            Plan::Ok(Bytes::from(encode_canonical(&TabCreateResponse::Ok(
                NEW_TAB.to_owned(),
            )))),
        ),
        (
            "workspace.placement.attach",
            Plan::Ok(Bytes::from(encode_canonical(&PlacementAttachResponse::Ok(
                NEW_PLACEMENT.to_owned(),
            )))),
        ),
        (
            "instance.close",
            Plan::Ok(Bytes::from(encode_canonical(
                &lattice_workspace::InstanceCloseResponse::Ok,
            ))),
        ),
    ]
}

fn instance_scripts(plan: Plan) -> Vec<(&'static str, Plan)> {
    vec![("instance.create", plan)]
}

#[test]
fn existing_tab_creation_skips_tab_create_and_confirms_in_order() {
    let mut world = World::new(&accept_all());
    let id = world.create(existing_tab());
    assert_eq!(id.ordinal(), 0, "case=deterministic_ids");
    assert_eq!(world.state(id).phase(), CreatePhase::InstanceCreate);

    let request: InstanceCreateRequest = world.next_call("instance.create");
    assert_eq!(request.app, "dev.lattice.demo");
    assert_eq!(request.project, FIXTURE_PROJECT);

    // The answered create does not advance the sequence before the
    // confirmed `/instances` record arrives.
    world.until("answered", |world| {
        world.step();
        world.state(id).instance().is_some()
    });
    for _ in 0..100 {
        world.step();
        assert_eq!(world.state(id).phase(), CreatePhase::InstanceConfirm);
        // No optimistic mutation: no placement anywhere in the shell frame.
        assert!(
            world.deck.frame().workspace().sessions()[0].tabs()[0]
                .placements()
                .is_empty(),
            "case=no_optimistic_placement"
        );
    }
    world.assert_no_call("workspace.tab.create");
    world.assert_no_call("workspace.placement.attach");

    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    // Tab creation is skipped entirely for an existing-tab target (AP-12).
    world.assert_no_call("workspace.tab.create");

    // The answered attach waits for the confirmed placement.
    world.until("attach-answered", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::PlacementConfirm
    });
    world.confirm_placement(TAB);
    world.until("created", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Created
    });
    let state = world.state(id);
    assert_eq!(state.instance().expect("instance").as_str(), NEW_IID);
    assert_eq!(state.placement(), Some(NEW_PLACEMENT));
    assert!(state.failure().is_none());
}

#[test]
fn new_tab_creation_creates_tab_between_and_waits_for_confirmation() {
    let mut world = World::new(&accept_all());
    let id = world.create(new_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();

    let request: lattice_workspace::TabCreateRequest = world.next_call("workspace.tab.create");
    assert_eq!(request.session, SESSION);
    // The answered tab create does not attach before the confirmed tab.
    world.assert_no_call("workspace.placement.attach");
    world.until("tab-confirming", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::TabConfirm
    });

    world.confirm_tab();
    let attach: lattice_workspace::PlacementAttachRequest =
        world.next_call("workspace.placement.attach");
    assert_eq!(attach.tab, NEW_TAB);
    assert_eq!(attach.instance, NEW_IID);

    world.until("placement-confirming", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::PlacementConfirm
    });
    world.confirm_placement(NEW_TAB);
    world.until("created", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Created
    });
}

#[test]
fn instance_create_typed_rejection_fails_with_stable_error_class() {
    let scripts = instance_scripts(Plan::Reject(Bytes::from(encode_canonical(
        &InstanceCreateResponse::Error(InstanceError::UnknownApp),
    ))));
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let failure = world.state(id).failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::InstanceCreate);
    assert_eq!(
        failure.error(),
        CreateError::Instance(InstanceError::UnknownApp)
    );
    assert!(
        world.state(id).instance().is_none(),
        "case=no_guessed_instance"
    );
    // Never retried, and nothing further is requested.
    world.assert_no_call("workspace.placement.attach");
}

#[test]
fn malformed_create_answer_is_unknown_and_never_retried() {
    let scripts = instance_scripts(Plan::Malformed);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let failure = world.state(id).failure().expect("failure");
    assert_eq!(failure.error(), CreateError::Unknown, "case=conservative");
    assert_eq!(failure.stage(), CreatePhase::InstanceCreate);
}

#[test]
fn transport_create_answer_is_unknown_and_never_retried() {
    let scripts = instance_scripts(Plan::Reset);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    assert_eq!(
        world.state(id).failure().expect("failure").error(),
        CreateError::Unknown
    );
}

#[test]
fn attach_typed_rejection_closes_the_instance_once() {
    let mut scripts = accept_all();
    scripts[2] = (
        "workspace.placement.attach",
        Plan::Reject(Bytes::from(encode_canonical(
            &PlacementAttachResponse::Error(WorkspaceError::UnknownInstance),
        ))),
    );
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");

    // AP-11 safe interpretation: the definitive typed rejection triggers
    // exactly one close of the created instance.
    let close: lattice_workspace::InstanceCloseRequest = world.next_call("instance.close");
    assert_eq!(close.iid, NEW_IID, "case=close_targets_created_instance");

    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let state = world.state(id);
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::Attach);
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::UnknownInstance)
    );
    assert_eq!(state.instance().expect("instance").as_str(), NEW_IID);
}

#[test]
fn attach_transport_failure_never_closes_and_preserves_the_instance() {
    let mut scripts = accept_all();
    scripts[2] = ("workspace.placement.attach", Plan::Reset);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");

    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let state = world.state(id);
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::Attach);
    assert_eq!(failure.error(), CreateError::Unknown);
    assert_eq!(
        state.instance().expect("instance preserved").as_str(),
        NEW_IID,
        "case=known_instance_preserved"
    );
    // The attach may have applied: no close is ever attempted.
    world.assert_no_call("instance.close");
}

#[test]
fn tab_create_typed_rejection_preserves_the_instance_without_close() {
    let mut scripts = accept_all();
    scripts[1] = (
        "workspace.tab.create",
        Plan::Reject(Bytes::from(encode_canonical(&TabCreateResponse::Error(
            WorkspaceError::BoundsExceeded,
        )))),
    );
    let mut world = World::new(&scripts);
    let id = world.create(new_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::TabCreateRequest>("workspace.tab.create");
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let state = world.state(id);
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::TabCreate);
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::BoundsExceeded)
    );
    assert!(state.instance().is_some(), "case=instance_preserved");
    world.assert_no_call("instance.close");
}

#[test]
fn rebind_fails_active_sequences_as_transport_class() {
    let scripts = instance_scripts(Plan::Silent);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    assert_eq!(world.state(id).phase(), CreatePhase::InstanceCreate);

    world.rebind();
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    assert_eq!(
        world.state(id).failure().expect("failure").error(),
        CreateError::Unknown,
        "case=rebind_transport_class"
    );
}

#[test]
fn rebind_does_not_restart_or_infer_confirmed_sequences() {
    let mut world = World::new(&accept_all());
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    world.until("confirming", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::PlacementConfirm
    });
    // Connection loss while waiting for the confirmed placement: the
    // answered attach may have applied, so the sequence fails unknown and
    // the worker's later commit must not resurrect it.
    world.rebind();
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    world.confirm_placement(TAB);
    for _ in 0..200 {
        world.step();
        assert_eq!(world.state(id).phase(), CreatePhase::Failed);
    }
    assert_eq!(
        world
            .state(id)
            .instance()
            .expect("instance preserved")
            .as_str(),
        NEW_IID
    );
}

#[test]
fn active_sequences_are_bounded_and_ids_are_deterministic() {
    let scripts = instance_scripts(Plan::Silent);
    let mut world = World::new(&scripts);
    let mut ids = Vec::new();
    for ordinal in 0..MAX_ACTIVE_CREATES {
        let id = world.create(existing_tab());
        assert_eq!(id.ordinal(), ordinal as u64, "case=deterministic");
        ids.push(id);
    }
    let busy_request =
        CreateRequest::new("dev.lattice.demo", FIXTURE_PROJECT, existing_tab()).expect("request");
    let busy = world.deck.session.create_instance(busy_request);
    assert_eq!(busy.err(), Some(CreateStartError::Busy), "case=bound");

    // A terminal entry stops counting, and forgetting drops it.
    world.rebind();
    world.until("failed", |world| {
        world.step();
        ids.iter()
            .all(|id| world.state(*id).phase() == CreatePhase::Failed)
    });
    assert!(
        world.deck.session.forget_create(ids[0]),
        "case=forget_terminal"
    );
    assert!(world.deck.session.create_state(ids[0]).is_none());
    let next = world.create(existing_tab());
    assert_eq!(next.ordinal(), MAX_ACTIVE_CREATES as u64);
    // Active entries are never forgotten.
    assert!(
        !world.deck.session.forget_create(next),
        "case=active_not_forgotten"
    );
}

#[test]
fn invalid_id_encoding_in_create_answer_is_conservative_unknown() {
    let scripts = instance_scripts(Plan::Ok(Bytes::from(encode_canonical(
        &InstanceCreateResponse::Ok("not-an-id".to_owned()),
    ))));
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    assert_eq!(
        world.state(id).failure().expect("failure").error(),
        CreateError::Unknown
    );
    assert!(world.state(id).instance().is_none());
}

#[test]
fn two_sequences_progress_independently() {
    let mut world = World::new(&accept_all());
    let first = world.create(existing_tab());
    let second = world.create(new_tab());
    assert_eq!((first.ordinal(), second.ordinal()), (0, 1));
    world.until("both-created-or-waiting", |world| {
        world.step();
        world.state(first).phase() == CreatePhase::InstanceConfirm
            && world.state(second).phase() == CreatePhase::InstanceConfirm
    });
    world.confirm_instance();
    // Both instances share the scripted id here; the test only proves the
    // machines advance independently of each other.
    world.until("both-attaching", |world| {
        world.step();
        matches!(
            world.state(first).phase(),
            CreatePhase::Attach | CreatePhase::PlacementConfirm | CreatePhase::Created
        ) && matches!(
            world.state(second).phase(),
            CreatePhase::TabCreate
                | CreatePhase::TabConfirm
                | CreatePhase::Attach
                | CreatePhase::PlacementConfirm
                | CreatePhase::Created
        )
    });
}

#[test]
fn dropped_call_task_reads_as_unknown_transport_class() {
    let scripts = instance_scripts(Plan::Silent);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    // The host drops the call task without driving it: local abandonment,
    // a closed receiver, never proof the action did not apply.
    for task in world.deck.take_tasks() {
        drop(task);
    }
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let failure = world.state(id).failure().expect("failure");
    assert_eq!(failure.error(), CreateError::Unknown);
    assert_eq!(failure.stage(), CreatePhase::InstanceCreate);
}

#[test]
fn attach_failure_is_visible_while_close_is_in_flight() {
    let mut scripts = accept_all();
    scripts[2] = (
        "workspace.placement.attach",
        Plan::Reject(Bytes::from(encode_canonical(
            &PlacementAttachResponse::Error(WorkspaceError::UnknownInstance),
        ))),
    );
    scripts[3] = ("instance.close", Plan::Silent);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    let close: lattice_workspace::InstanceCloseRequest = world.next_call("instance.close");
    assert_eq!(close.iid, NEW_IID, "case=close_targets_created_instance");

    world.until("closing", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::CloseInstance
    });
    let state = world.state(id);
    assert_eq!(state.phase(), CreatePhase::CloseInstance, "case=phase");
    let failure = state.failure().expect("attach failure surfaced early");
    assert_eq!(failure.stage(), CreatePhase::Attach, "case=stage");
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::UnknownInstance),
        "case=error"
    );
    assert_eq!(
        state.instance().expect("instance").as_str(),
        NEW_IID,
        "case=instance_preserved"
    );
    for _ in 0..100 {
        world.step();
        assert_eq!(
            world.state(id).phase(),
            CreatePhase::CloseInstance,
            "case=waits_for_silent_close"
        );
        assert_eq!(
            world.state(id).failure().expect("failure").stage(),
            CreatePhase::Attach,
            "case=failure_stays_visible"
        );
    }
}

#[test]
fn rebind_during_close_preserves_typed_attach_failure() {
    let mut scripts = accept_all();
    scripts[2] = (
        "workspace.placement.attach",
        Plan::Reject(Bytes::from(encode_canonical(
            &PlacementAttachResponse::Error(WorkspaceError::UnknownInstance),
        ))),
    );
    scripts[3] = ("instance.close", Plan::Silent);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    world.next_call::<lattice_workspace::InstanceCloseRequest>("instance.close");
    world.until("closing", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::CloseInstance
    });

    world.rebind();
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let state = world.state(id);
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::Attach, "case=stage");
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::UnknownInstance),
        "case=typed_attach_failure_survives_rebind"
    );
    assert_eq!(
        state.instance().expect("instance").as_str(),
        NEW_IID,
        "case=instance_preserved"
    );
}

#[test]
fn close_rejected_outcome_preserves_typed_attach_failure() {
    let mut scripts = accept_all();
    scripts[2] = (
        "workspace.placement.attach",
        Plan::Reject(Bytes::from(encode_canonical(
            &PlacementAttachResponse::Error(WorkspaceError::UnknownInstance),
        ))),
    );
    scripts[3] = (
        "instance.close",
        Plan::Reject(Bytes::from(encode_canonical(
            &InstanceCloseResponse::Error(InstanceError::NotPaneMode),
        ))),
    );
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    world.next_call::<lattice_workspace::InstanceCloseRequest>("instance.close");
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let state = world.state(id);
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::Attach, "case=stage");
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::UnknownInstance),
        "case=close_rejection_does_not_replace_attach_failure"
    );
    assert_eq!(
        state.instance().expect("instance").as_str(),
        NEW_IID,
        "case=instance_preserved"
    );
    for _ in 0..100 {
        world.step();
        assert_eq!(
            world.state(id).phase(),
            CreatePhase::Failed,
            "case=close_attempted_once"
        );
    }
}

#[test]
fn close_transport_outcome_preserves_typed_attach_failure() {
    let mut scripts = accept_all();
    scripts[2] = (
        "workspace.placement.attach",
        Plan::Reject(Bytes::from(encode_canonical(
            &PlacementAttachResponse::Error(WorkspaceError::UnknownInstance),
        ))),
    );
    scripts[3] = ("instance.close", Plan::Reset);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    world.next_call::<lattice_workspace::InstanceCloseRequest>("instance.close");
    world.until("failed", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Failed
    });
    let state = world.state(id);
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::Attach, "case=stage");
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::UnknownInstance),
        "case=close_transport_does_not_replace_attach_failure"
    );
    assert_eq!(
        state.instance().expect("instance").as_str(),
        NEW_IID,
        "case=instance_preserved"
    );
}

#[test]
fn non_conforming_tab_id_is_conservative_unknown() {
    let cases = [
        ("empty", String::new()),
        ("overbound", "t".repeat(WSPC_MAX_ID_BYTES + 1)),
    ];
    for (name, bad) in cases {
        let mut scripts = accept_all();
        scripts[1] = (
            "workspace.tab.create",
            Plan::Ok(Bytes::from(encode_canonical(&TabCreateResponse::Ok(bad)))),
        );
        let mut world = World::new(&scripts);
        let id = world.create(new_tab());
        world.next_call::<InstanceCreateRequest>("instance.create");
        world.confirm_instance();
        world.until("failed", |world| {
            world.step();
            world.state(id).phase() == CreatePhase::Failed
        });
        let state = world.state(id);
        let failure = state.failure().expect("failure");
        assert_eq!(failure.stage(), CreatePhase::TabCreate, "case={name}");
        assert_eq!(failure.error(), CreateError::Unknown, "case={name}");
        assert!(state.instance().is_some(), "case={name}_instance_kept");
        assert!(state.tab().is_none(), "case={name}_tab_not_stored");
        assert!(state.placement().is_none(), "case={name}_no_placement");
        world.assert_no_call("workspace.placement.attach");
        world.assert_no_call("instance.close");
    }
}

#[test]
fn non_conforming_placement_id_is_conservative_unknown() {
    let cases = [
        ("empty", String::new()),
        ("overbound", "p".repeat(WSPC_MAX_ID_BYTES + 1)),
    ];
    for (name, bad) in cases {
        let mut scripts = accept_all();
        scripts[2] = (
            "workspace.placement.attach",
            Plan::Ok(Bytes::from(encode_canonical(&PlacementAttachResponse::Ok(
                bad,
            )))),
        );
        let mut world = World::new(&scripts);
        let id = world.create(existing_tab());
        world.next_call::<InstanceCreateRequest>("instance.create");
        world.confirm_instance();
        world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
        world.until("failed", |world| {
            world.step();
            world.state(id).phase() == CreatePhase::Failed
        });
        let state = world.state(id);
        let failure = state.failure().expect("failure");
        assert_eq!(failure.stage(), CreatePhase::Attach, "case={name}");
        assert_eq!(failure.error(), CreateError::Unknown, "case={name}");
        assert!(state.instance().is_some(), "case={name}_instance_kept");
        assert!(
            state.placement().is_none(),
            "case={name}_placement_not_stored"
        );
        world.assert_no_call("instance.close");
    }
}

#[test]
fn placement_confirmation_requires_created_instance() {
    const OTHER_IID: &str = "22222222222222222222222222222222";
    let mut world = World::new(&accept_all());
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    world.until("confirming", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::PlacementConfirm
    });

    world.worker.commit(
        WORKSPACE_STREAM,
        workspace_with_tabs(vec![tab(TAB, vec![placement(NEW_PLACEMENT, OTHER_IID)])]),
    );
    for _ in 0..100 {
        world.step();
        assert_eq!(
            world.state(id).phase(),
            CreatePhase::PlacementConfirm,
            "case=placement_id_of_other_instance_does_not_confirm"
        );
    }

    world.confirm_placement(TAB);
    world.until("created", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::Created
    });
    assert_eq!(
        world.state(id).instance().expect("instance").as_str(),
        NEW_IID
    );
    assert_eq!(world.state(id).placement(), Some(NEW_PLACEMENT));
}

#[test]
fn terminal_entries_are_bounded_oldest_pruned_first() {
    let scripts = instance_scripts(Plan::Reset);
    let mut world = World::new(&scripts);
    let mut ids = Vec::new();
    for _ in 0..=MAX_TERMINAL_CREATES + 1 {
        let id = world.create(existing_tab());
        ids.push(id);
        world.until("failed", |world| {
            world.step();
            world.state(id).phase() == CreatePhase::Failed
        });
    }
    assert!(
        world.deck.session.create_state(ids[0]).is_none(),
        "case=oldest_pruned"
    );
    assert!(
        world.deck.session.create_state(ids[1]).is_none(),
        "case=second_oldest_pruned"
    );
    assert!(
        world.deck.session.create_state(ids[2]).is_some(),
        "case=retained_at_cap"
    );
    assert!(
        world
            .deck
            .session
            .create_state(*ids.last().expect("last"))
            .is_some(),
        "case=newest_retained"
    );
    assert!(
        !world.deck.session.forget_create(ids[0]),
        "case=pruned_is_unknown"
    );
    assert!(
        world.deck.session.forget_create(ids[2]),
        "case=forget_retained_terminal"
    );
    assert!(world.deck.session.create_state(ids[2]).is_none());
}

#[test]
fn unknown_create_id_is_absent() {
    let mut other = World::new(&accept_all());
    let unknown = other.create(existing_tab());
    let mut world = World::new(&instance_scripts(Plan::Silent));
    assert!(
        world.deck.session.create_state(unknown).is_none(),
        "case=unknown_state"
    );
    assert!(
        !world.deck.session.forget_create(unknown),
        "case=unknown_forget"
    );
}

fn pair_sequence_scripts() -> Vec<(&'static str, Plan)> {
    const IID_A: &str = "11111111111111111111111111111111";
    const IID_B: &str = "22222222222222222222222222222222";
    const PL_A: &str = "placement-a";
    const PL_B: &str = "placement-b";
    vec![
        (
            "instance.create",
            Plan::sequence(vec![
                Plan::Ok(Bytes::from(encode_canonical(&InstanceCreateResponse::Ok(
                    IID_A.to_owned(),
                )))),
                Plan::Ok(Bytes::from(encode_canonical(&InstanceCreateResponse::Ok(
                    IID_B.to_owned(),
                )))),
            ]),
        ),
        (
            "workspace.placement.attach",
            Plan::sequence(vec![
                Plan::Ok(Bytes::from(encode_canonical(&PlacementAttachResponse::Ok(
                    PL_A.to_owned(),
                )))),
                Plan::Ok(Bytes::from(encode_canonical(&PlacementAttachResponse::Ok(
                    PL_B.to_owned(),
                )))),
            ]),
        ),
    ]
}

fn start_pair_instances(world: &mut World) -> (CreateId, CreateId, String, String) {
    const IID_A: &str = "11111111111111111111111111111111";
    const IID_B: &str = "22222222222222222222222222222222";
    let first = world.create(existing_tab());
    let second = world.create(existing_tab());
    assert_eq!((first.ordinal(), second.ordinal()), (0, 1));
    world.until("both-answered", |world| {
        world.step();
        world.state(first).instance().is_some() && world.state(second).instance().is_some()
    });
    let first_iid = world
        .state(first)
        .instance()
        .expect("first instance")
        .as_str()
        .to_owned();
    let second_iid = world
        .state(second)
        .instance()
        .expect("second instance")
        .as_str()
        .to_owned();
    assert_ne!(first_iid, second_iid, "case=distinct_instances");
    let mut pair = [first_iid.as_str(), second_iid.as_str()];
    pair.sort_unstable();
    assert_eq!(pair, [IID_A, IID_B], "case=both_scripted_instances");
    (first, second, first_iid, second_iid)
}

fn attach_pair(
    world: &mut World,
    first: CreateId,
    second: CreateId,
    first_iid: &str,
    second_iid: &str,
) -> (String, String) {
    let records = [(first_iid, pane_record()), (second_iid, pane_record())];
    world.worker.commit(INSTANCES_STREAM, directory(&records));
    world.until("both-attached", |world| {
        world.step();
        world.state(first).phase() == CreatePhase::PlacementConfirm
            && world.state(second).phase() == CreatePhase::PlacementConfirm
    });
    let first_pl = world
        .state(first)
        .placement()
        .expect("first placement")
        .to_owned();
    let second_pl = world
        .state(second)
        .placement()
        .expect("second placement")
        .to_owned();
    assert_ne!(first_pl, second_pl, "case=distinct_placements");
    (first_pl, second_pl)
}

#[test]
fn two_sequences_track_distinct_ids_and_confirmations() {
    let mut world = World::new(&pair_sequence_scripts());
    let (first, second, first_iid, second_iid) = start_pair_instances(&mut world);
    let (first_pl, second_pl) = attach_pair(&mut world, first, second, &first_iid, &second_iid);

    world.worker.commit(
        WORKSPACE_STREAM,
        workspace_with_tabs(vec![tab(TAB, vec![placement(&first_pl, &first_iid)])]),
    );
    world.until("first-created", |world| {
        world.step();
        world.state(first).phase() == CreatePhase::Created
    });
    for _ in 0..100 {
        world.step();
        assert_eq!(
            world.state(second).phase(),
            CreatePhase::PlacementConfirm,
            "case=no_cross_confirmation"
        );
    }

    world.worker.commit(
        WORKSPACE_STREAM,
        workspace_with_tabs(vec![tab(
            TAB,
            vec![
                placement(&first_pl, &first_iid),
                placement(&second_pl, &second_iid),
            ],
        )]),
    );
    world.until("second-created", |world| {
        world.step();
        world.state(second).phase() == CreatePhase::Created
    });
    assert_eq!(world.state(first).placement(), Some(first_pl.as_str()));
    assert_eq!(world.state(second).placement(), Some(second_pl.as_str()));
}

#[test]
fn fail_create_unknown_fails_one_active_sequence_and_ignores_terminal() {
    let mut world = World::new(&instance_scripts(Plan::Silent));
    let id = world.create(existing_tab());
    let _ = world.next_call::<InstanceCreateRequest>("instance.create");
    assert!(
        world.deck.session.fail_create_unknown(id),
        "case=active-failed"
    );
    let state = world.state(id);
    assert_eq!(state.phase(), CreatePhase::Failed, "case=phase");
    assert_eq!(
        state.failure().expect("failure").error(),
        CreateError::Unknown,
        "case=conservative-unknown"
    );
    assert!(
        !world.deck.session.fail_create_unknown(id),
        "case=terminal-unchanged"
    );
    assert!(world.deck.session.forget_create(id), "case=forgotten");
    assert!(
        !world.deck.session.fail_create_unknown(id),
        "case=unknown-ignored"
    );
}

#[test]
fn fail_create_unknown_preserves_typed_attach_failure_during_close() {
    let mut scripts = accept_all();
    scripts[2] = (
        "workspace.placement.attach",
        Plan::Reject(Bytes::from(encode_canonical(
            &PlacementAttachResponse::Error(WorkspaceError::DuplicateAttachment),
        ))),
    );
    scripts[3] = ("instance.close", Plan::Silent);
    let mut world = World::new(&scripts);
    let id = world.create(existing_tab());
    world.next_call::<InstanceCreateRequest>("instance.create");
    world.confirm_instance();
    world.next_call::<lattice_workspace::PlacementAttachRequest>("workspace.placement.attach");
    world.next_call::<lattice_workspace::InstanceCloseRequest>("instance.close");
    world.until("closing", |world| {
        world.step();
        world.state(id).phase() == CreatePhase::CloseInstance
    });
    assert!(
        world.deck.session.fail_create_unknown(id),
        "case=closing-failed"
    );
    let state = world.state(id);
    assert_eq!(state.phase(), CreatePhase::Failed, "case=phase");
    let failure = state.failure().expect("failure");
    assert_eq!(failure.stage(), CreatePhase::Attach, "case=stage");
    assert_eq!(
        failure.error(),
        CreateError::Workspace(WorkspaceError::DuplicateAttachment),
        "case=typed-attach-error-preserved"
    );
    assert_eq!(
        state.instance().expect("instance").as_str(),
        NEW_IID,
        "case=instance-preserved"
    );
    assert!(world.deck.session.forget_create(id), "case=forgotten");
}

#[test]
fn request_and_target_constructors_validate_bounds() {
    let request =
        CreateRequest::new("dev.lattice.demo", FIXTURE_PROJECT, existing_tab()).expect("request");
    assert_eq!(request.app(), "dev.lattice.demo");
    assert_eq!(request.project(), FIXTURE_PROJECT);
    assert_eq!(request.target().tab(), Some(TAB));
    assert_eq!(request.target().session(), None);

    let valid = CreateTarget::new_tab(SESSION, "New").expect("target");
    assert_eq!(valid.session(), Some(SESSION));
    assert_eq!(valid.title(), Some("New"));
    assert_eq!(valid.tab(), None);
    assert!(
        CreateTarget::new_tab(SESSION, "").is_some(),
        "case=empty_title_allowed"
    );

    let over_app = "a".repeat(IDIR_MAX_APP_BYTES + 1);
    assert!(
        CreateRequest::new(over_app, FIXTURE_PROJECT, existing_tab()).is_none(),
        "case=overbound_app"
    );
    assert!(
        CreateRequest::new("bad app", FIXTURE_PROJECT, existing_tab()).is_none(),
        "case=bad_app"
    );
    assert!(
        CreateRequest::new("dev.lattice.demo", "not-an-id", existing_tab()).is_none(),
        "case=bad_project"
    );
    assert!(CreateTarget::existing_tab("").is_none(), "case=empty_tab");
    assert!(
        CreateTarget::existing_tab("t".repeat(WSPC_MAX_ID_BYTES + 1)).is_none(),
        "case=overbound_tab"
    );
    assert!(
        CreateTarget::new_tab("", "New").is_none(),
        "case=empty_session"
    );
    assert!(
        CreateTarget::new_tab(SESSION, "t".repeat(WSPC_MAX_TITLE_BYTES + 1)).is_none(),
        "case=overbound_title"
    );
    assert_eq!(CreateStartError::Busy.code(), "deck.create_busy");
}
