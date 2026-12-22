//! Host app-picker tests: picker entries by build feature, scripted worker
//! creation sequences through the sequencer, confirmation gating, failures,
//! rebind/loss conservatism, duplicate refusal, bounded cleanup, and the
//! real demo-worker end-to-end path.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;

use gpui::{Entity, VisualTestContext};
#[cfg(not(feature = "test-apps"))]
use lattice_app_package::PkgError;
use lattice_app_package::{
    GetRequest, GetResponse, METHOD_GET, decode_canonical, encode_canonical,
};
use lattice_deck_gpui::Delivery;
#[cfg(feature = "test-apps")]
use lattice_deck_model::PlacementContent;
use lattice_deck_model::{
    AppPickerEntry, AppPickerFrame, AppPickerTarget, ChromeInput, LinkState, ShellFrame,
};
use lattice_link_contract::{NodeId, PeerState};
use lattice_node::PeerStatus;
use lattice_reliable_memory::{MemoryConn, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{
    InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest, InstanceCreateResponse,
    InstanceError, METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE, METHOD_PLACEMENT_ATTACH,
    METHOD_TAB_CREATE, PlacementAttachRequest, PlacementAttachResponse, TabCreateRequest,
    TabCreateResponse, WorkspaceError,
};
use tokio::sync::watch;

#[cfg(feature = "test-apps")]
use super::connect;
use super::{
    MAX_ROUNDS, ROUND_SLEEP, TestIo, chrome, memory_uplink_for, open, peer, pinned, send, shown,
    test_host, wait, worker_of,
};
#[cfg(feature = "test-apps")]
use crate::demo_worker::WORKER_NODE;
use crate::host::DeckHost;
use crate::link::Connection;

const CALL_LOG_LEN: usize = 16;
const PROJECT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SESSION: &str = "session-1";
const TAB: &str = "tab-1";
const NEW_IID: &str = "11111111111111111111111111111111";
const NEW_TAB: &str = "tab-new";
const NEW_PLACEMENT: &str = "placement-new";
pub(super) const SAMPLE: &str = "dev.lattice.sample";
const SAMPLE_PACKAGE_ID: &str = "c6998f7689d1c9ab3834f6a6dee5610c59164162802ba90430df2b70306a2244";

/// Scripted answer of one picker test worker for `instance.create`.
#[derive(Clone)]
pub(super) enum InstancePlan {
    /// Answers `ok` with the given instance id.
    Ok(String),
    /// Answers the typed `InstanceError`.
    Error(InstanceError),
    /// Answers non-canonically decodable bytes.
    Malformed,
    /// Resets the call stream.
    Reset,
    /// Holds the answer until released, then resets.
    Silent { release: watch::Receiver<bool> },
    /// Holds the response until released.
    Gated {
        response: InstanceCreateResponse,
        release: watch::Receiver<bool>,
    },
}

/// Scripted answer of one picker test worker for workspace methods.
#[derive(Clone)]
pub(super) enum WorkspacePlan {
    /// Answers `ok` with the given id.
    Ok(String),
    /// Answers the typed `WorkspaceError`.
    Error(WorkspaceError),
}

/// Scripted answer of one picker test worker for `instance.close`.
#[derive(Clone)]
pub(super) enum ClosePlan {
    /// Answers `ok`.
    Ok,
    /// Holds the answer until released, then resets.
    Silent { release: watch::Receiver<bool> },
}

/// Scripted answers for every picker method.
#[derive(Clone)]
pub(super) struct PickerPlans {
    pub(super) instance: InstancePlan,
    pub(super) tab: WorkspacePlan,
    pub(super) attach: WorkspacePlan,
    pub(super) close: ClosePlan,
}

impl PickerPlans {
    pub(super) fn all_ok() -> Self {
        Self {
            instance: InstancePlan::Ok(NEW_IID.to_owned()),
            tab: WorkspacePlan::Ok(NEW_TAB.to_owned()),
            attach: WorkspacePlan::Ok(NEW_PLACEMENT.to_owned()),
            close: ClosePlan::Ok,
        }
    }
}

/// One call logged by the scripted picker worker.
#[derive(Debug)]
pub(super) enum PickerCall {
    InstanceCreate(InstanceCreateRequest),
    TabCreate(TabCreateRequest),
    PlacementAttach(PlacementAttachRequest),
    InstanceClose(InstanceCloseRequest),
}

pub(super) fn spawn_scripted(plans: PickerPlans) -> (RpcConn<MemoryConn>, Receiver<PickerCall>) {
    let (deck, worker) = conn_pair(peer(81), peer(82)).expect("memory pair");
    let (log_tx, log_rx) = sync_channel(CALL_LOG_LEN);
    thread::Builder::new()
        .name("scripted-picker-worker".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("test runtime builds");
            runtime.block_on(async move {
                let mut methods = MethodRouter::new();
                register_instance(&mut methods, plans.instance, log_tx.clone());
                register_tab(&mut methods, plans.tab, log_tx.clone());
                register_attach(&mut methods, plans.attach, log_tx.clone());
                register_close(&mut methods, plans.close, log_tx);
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

fn register_instance(
    methods: &mut MethodRouter<MemorySendStream>,
    plan: InstancePlan,
    log_tx: SyncSender<PickerCall>,
) {
    if matches!(plan, InstancePlan::Malformed) {
        methods.register_unary_typed::<InstanceCreateRequest, (u8, u8), _, _>(
            METHOD_INSTANCE_CREATE,
            move |request| {
                let log_tx = log_tx.clone();
                async move {
                    log_tx
                        .try_send(PickerCall::InstanceCreate(request))
                        .expect("call log has room");
                    Ok((0, 5))
                }
            },
        );
        return;
    }
    methods.register_unary_typed::<InstanceCreateRequest, InstanceCreateResponse, _, _>(
        METHOD_INSTANCE_CREATE,
        move |request| {
            let log_tx = log_tx.clone();
            let plan = plan.clone();
            async move {
                log_tx
                    .try_send(PickerCall::InstanceCreate(request))
                    .expect("call log has room");
                match plan {
                    InstancePlan::Ok(id) => Ok(InstanceCreateResponse::Ok(id)),
                    InstancePlan::Error(error) => Ok(InstanceCreateResponse::Error(error)),
                    InstancePlan::Reset => {
                        Err(RpcError::UnknownMethod(METHOD_INSTANCE_CREATE.to_owned()))
                    }
                    InstancePlan::Silent { release } => {
                        let mut release = release;
                        drop(release.wait_for(|open| *open).await);
                        Err(RpcError::UnknownMethod(METHOD_INSTANCE_CREATE.to_owned()))
                    }
                    InstancePlan::Gated { response, release } => {
                        let mut release = release;
                        drop(release.wait_for(|open| *open).await);
                        Ok(response)
                    }
                    InstancePlan::Malformed => {
                        Ok(InstanceCreateResponse::Error(InstanceError::UnknownApp))
                    }
                }
            }
        },
    );
}

fn register_tab(
    methods: &mut MethodRouter<MemorySendStream>,
    plan: WorkspacePlan,
    log_tx: SyncSender<PickerCall>,
) {
    methods.register_unary_typed::<TabCreateRequest, TabCreateResponse, _, _>(
        METHOD_TAB_CREATE,
        move |request| {
            let log_tx = log_tx.clone();
            let plan = plan.clone();
            async move {
                log_tx
                    .try_send(PickerCall::TabCreate(request))
                    .expect("call log has room");
                match plan {
                    WorkspacePlan::Ok(id) => Ok(TabCreateResponse::Ok(id)),
                    WorkspacePlan::Error(error) => Ok(TabCreateResponse::Error(error)),
                }
            }
        },
    );
}

fn register_attach(
    methods: &mut MethodRouter<MemorySendStream>,
    plan: WorkspacePlan,
    log_tx: SyncSender<PickerCall>,
) {
    methods.register_unary_typed::<PlacementAttachRequest, PlacementAttachResponse, _, _>(
        METHOD_PLACEMENT_ATTACH,
        move |request| {
            let log_tx = log_tx.clone();
            let plan = plan.clone();
            async move {
                log_tx
                    .try_send(PickerCall::PlacementAttach(request))
                    .expect("call log has room");
                match plan {
                    WorkspacePlan::Ok(id) => Ok(PlacementAttachResponse::Ok(id)),
                    WorkspacePlan::Error(error) => Ok(PlacementAttachResponse::Error(error)),
                }
            }
        },
    );
}

fn register_close(
    methods: &mut MethodRouter<MemorySendStream>,
    plan: ClosePlan,
    log_tx: SyncSender<PickerCall>,
) {
    methods.register_unary_typed::<InstanceCloseRequest, InstanceCloseResponse, _, _>(
        METHOD_INSTANCE_CLOSE,
        move |request| {
            let log_tx = log_tx.clone();
            let plan = plan.clone();
            async move {
                log_tx
                    .try_send(PickerCall::InstanceClose(request))
                    .expect("call log has room");
                match plan {
                    ClosePlan::Ok => Ok(InstanceCloseResponse::Ok),
                    ClosePlan::Silent { release } => {
                        let mut release = release;
                        drop(release.wait_for(|open| *open).await);
                        Err(RpcError::UnknownMethod(METHOD_INSTANCE_CLOSE.to_owned()))
                    }
                }
            }
        },
    );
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

fn workspace_with_tabs(tabs: Vec<Node>) -> Node {
    let session = object(
        "session",
        &[
            ("id", Node::string(SESSION)),
            ("project", Node::string(PROJECT_A)),
            ("title", Node::string("Session")),
            ("tabs", Node::List(tabs)),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

fn directory(records: &[(&str, &str)]) -> Node {
    let entries = records
        .iter()
        .map(|(iid, app)| {
            let record = object(
                "instance",
                &[
                    ("app", Node::string(app)),
                    ("package", Node::string("pkg")),
                    ("mode", Node::string("pane")),
                    ("project", Node::string(PROJECT_A)),
                    ("phase", Node::string("running")),
                    ("params", Node::string("")),
                    ("extension_points", Node::List(Vec::new())),
                ],
            );
            ((*iid).to_owned(), record)
        })
        .collect::<BTreeMap<_, _>>();
    Node::Map(entries)
}

fn projects_map() -> Node {
    let record = object(
        "project",
        &[
            ("name", Node::string("Alpha")),
            ("folder", Node::string("/work/alpha")),
            ("created", Node::number(1.0).expect("ordinal")),
        ],
    );
    Node::Map(BTreeMap::from([(PROJECT_A.to_owned(), record)]))
}

fn connected_host(
    worker_peer: NodeId,
    rpc: RpcConn<MemoryConn>,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    lattice_deck_model::WorkerId,
) {
    connected_host_with_entries(
        worker_peer,
        rpc,
        Some(vec![AppPickerEntry::new(SAMPLE, "Sample")]),
    )
}

fn connected_host_with_entries(
    worker_peer: NodeId,
    rpc: RpcConn<MemoryConn>,
    entries: Option<Vec<AppPickerEntry>>,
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
        if let Some(entries) = entries {
            host.test_set_picker_entries(entries);
        }
        host.test_ingest_projects(&worker, &projects_map());
        host.test_ingest_workspace(
            &worker,
            &workspace_with_tabs(vec![tab(TAB, "Tab", Vec::new())]),
        );
    });
    (host, cx, worker)
}

fn setup(
    plans: PickerPlans,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    lattice_deck_model::WorkerId,
    Receiver<PickerCall>,
) {
    let (rpc, calls) = spawn_scripted(plans);
    let worker_peer = peer(71);
    let (host, cx, worker) = connected_host(worker_peer, rpc);
    (host, cx, worker, calls)
}

fn open_picker(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    target: AppPickerTarget,
) -> (Delivery, ShellFrame) {
    send(host, cx, chrome(ChromeInput::OpenAppPicker(target)))
}

fn submit_entry(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    app: &str,
) -> (Delivery, ShellFrame) {
    send(
        host,
        cx,
        chrome(ChromeInput::SubmitAppPickerEntry {
            app: app.to_owned(),
        }),
    )
}

fn picker_frame(frame: &ShellFrame) -> &AppPickerFrame {
    frame.app_picker()
}

fn wait_call(cx: &mut VisualTestContext, log: &Receiver<PickerCall>) -> PickerCall {
    for _ in 0..MAX_ROUNDS {
        cx.run_until_parked();
        match log.try_recv() {
            Ok(call) => return call,
            Err(TryRecvError::Empty) => thread::sleep(ROUND_SLEEP),
            Err(TryRecvError::Disconnected) => panic!("worker log closed before a call"),
        }
    }
    panic!("case=request timed out");
}

fn pump_and_wait_call(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    log: &Receiver<PickerCall>,
) -> PickerCall {
    for _ in 0..MAX_ROUNDS {
        host.update(cx, |host, cx| drop(host.test_pump(cx)));
        cx.run_until_parked();
        if let Ok(call) = log.try_recv() {
            return call;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=pumped request timed out");
}

fn pump_until_picker_closed(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> ShellFrame {
    for _ in 0..MAX_ROUNDS {
        let frame = host.update(cx, |host, cx| host.test_pump(cx));
        cx.run_until_parked();
        if *frame.app_picker() == AppPickerFrame::Closed {
            return frame;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=picker did not close");
}

fn assert_no_call(cx: &mut VisualTestContext, log: &Receiver<PickerCall>) {
    for _ in 0..100 {
        cx.run_until_parked();
        match log.try_recv() {
            Ok(call) => panic!("unexpected call {call:?}"),
            Err(TryRecvError::Empty) => thread::sleep(ROUND_SLEEP),
            Err(TryRecvError::Disconnected) => return,
        }
    }
}

fn wait_picker_error(
    case: &str,
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    code: &'static str,
) -> ShellFrame {
    for _ in 0..MAX_ROUNDS {
        let frame = host.update(cx, |host, cx| host.test_pump(cx));
        cx.run_until_parked();
        if matches!(
            picker_frame(&frame),
            AppPickerFrame::Open(dialog) if dialog.error() == Some(code)
        ) {
            return frame;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case={case} picker error {code} timed out");
}

#[test]
fn host_picker_entries_are_host_supplied_by_feature() {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let deck = test_host(io, Vec::new(), None);
    let entries = deck.picker_entries();
    let terminal = AppPickerEntry::new(lattice_terminal_package::APP_ID, "Terminal");
    #[cfg(feature = "test-apps")]
    assert_eq!(
        entries,
        [terminal, AppPickerEntry::new(SAMPLE, "Sample")],
        "case=test-apps-entry"
    );
    #[cfg(not(feature = "test-apps"))]
    assert_eq!(entries, [terminal], "case=shipping-terminal-entry");
}

#[test]
fn sample_package_is_served_only_in_test_apps_build() {
    let (pulled_tx, pulled) = sync_channel(1);
    let rpc = crate::demo_worker::spawn_worker(move |rpc| {
        let request = encode_canonical(&GetRequest {
            id: SAMPLE_PACKAGE_ID.to_owned(),
        });
        let answer = super::block_on(rpc.unary_call_bytes(METHOD_GET, &request));
        pulled_tx.send(answer.ok()).expect("test waits");
    })
    .expect("worker thread starts");
    let (deck, _probe) = super::deck_over(rpc);
    let (_host, cx) = open(deck);
    for _ in 0..MAX_ROUNDS {
        cx.run_until_parked();
        if let Ok(answer) = pulled.try_recv() {
            let bytes = answer.expect("pkg.get answered");
            let response: GetResponse = decode_canonical(&bytes).expect("canonical answer");
            #[cfg(feature = "test-apps")]
            assert_eq!(
                response,
                GetResponse::Ok(lattice_sample_package::PACKAGE_BYTES.to_vec()),
                "case=test-apps-served"
            );
            #[cfg(not(feature = "test-apps"))]
            assert_eq!(
                response,
                GetResponse::Error(PkgError::UnknownPackage),
                "case=shipping-not-served"
            );
            return;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=pull timed out");
}

fn assert_created_closed(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
    create_id: lattice_deck_session::CreateId,
    frame: &ShellFrame,
) {
    assert_eq!(
        *picker_frame(frame),
        AppPickerFrame::Closed,
        "case=created-closes-picker"
    );
    assert!(
        !host.read_with(cx, |host, _| host.has_picker_create(worker)),
        "case=host-tracking-cleared"
    );
    assert!(
        host.read_with(cx, |host, _| host
            .session_create_state(worker, create_id)
            .is_none()),
        "case=terminal-create-forgotten"
    );
    let tabs = frame.workspace().sessions()[0].tabs();
    assert_eq!(tabs.len(), 2, "case=confirmed-tab-count");
    assert_eq!(tabs[1].placements().len(), 1, "case=confirmed-placement");
    assert_eq!(
        frame.workspace().active_tab().map(|tab| tab.id()),
        Some(NEW_TAB),
        "case=created-tab-activated"
    );
}

fn start_picker_create(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
) -> lattice_deck_session::CreateId {
    assert_eq!(
        open_picker(host, cx, AppPickerTarget::new_tab(SESSION)).0,
        Delivery::Accepted
    );
    let (delivery, frame) = submit_entry(host, cx, SAMPLE);
    assert_eq!(delivery, Delivery::Accepted, "case=submit");
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if dialog.pending()),
        "case=pending-frame"
    );
    assert!(host.read_with(cx, |host, _| host.has_picker_create(worker)));
    host.read_with(cx, |host, _| host.picker_create_id(worker))
        .expect("tracked create id")
}

fn ingest_directory_for(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
) {
    host.update(cx, |host, _| {
        host.test_ingest_directory(worker, &directory(&[(NEW_IID, SAMPLE)]));
    });
}

fn ingest_tabs_for(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
    worker: &lattice_deck_model::WorkerId,
    tabs: Vec<Node>,
) {
    host.update(cx, |host, _| {
        host.test_ingest_workspace(worker, &workspace_with_tabs(tabs));
    });
}

#[test]
fn new_tab_picker_create_walks_confirmed_replicas_in_order() {
    let (host, mut cx, worker, calls) = setup(PickerPlans::all_ok());
    let create_id = start_picker_create(&host, &mut cx, &worker);
    assert!(
        host.read_with(&cx, |host, _| host
            .session_create_state(&worker, create_id)
            .is_some()),
        "case=sequence-known"
    );
    let call = wait_call(&mut cx, &calls);
    let PickerCall::InstanceCreate(request) = call else {
        panic!("expected instance.create, got {call:?}");
    };
    assert_eq!(request.app, SAMPLE, "case=instance-app");
    assert_eq!(request.project, PROJECT_A, "case=session-project");
    assert_no_call(&mut cx, &calls);

    ingest_directory_for(&host, &mut cx, &worker);
    let call = pump_and_wait_call(&host, &mut cx, &calls);
    let PickerCall::TabCreate(request) = call else {
        panic!("expected workspace.tab.create, got {call:?}");
    };
    assert_eq!(request.session, SESSION, "case=tab-session");
    let words: Vec<&str> = request.title.split(' ').collect();
    assert_eq!(words.len(), 2, "case=two-word-title {}", request.title);
    assert!(
        matches!(picker_frame(&shown(&host, &mut cx)), AppPickerFrame::Open(dialog) if dialog.pending()),
        "case=still-pending-after-tab-answer"
    );

    ingest_tabs_for(
        &host,
        &mut cx,
        &worker,
        vec![
            tab(TAB, "Tab", Vec::new()),
            tab(NEW_TAB, "Untitled", Vec::new()),
        ],
    );
    let call = pump_and_wait_call(&host, &mut cx, &calls);
    let PickerCall::PlacementAttach(request) = call else {
        panic!("expected workspace.placement.attach, got {call:?}");
    };
    assert_eq!(request.tab, NEW_TAB, "case=attach-tab");
    assert_eq!(request.instance, NEW_IID, "case=attach-instance");

    ingest_tabs_for(
        &host,
        &mut cx,
        &worker,
        vec![
            tab(TAB, "Tab", Vec::new()),
            tab(NEW_TAB, "Untitled", vec![placement(NEW_PLACEMENT, NEW_IID)]),
        ],
    );
    let frame = pump_until_picker_closed(&host, &mut cx);
    assert_created_closed(&host, &mut cx, &worker, create_id, &frame);
    assert_no_call(&mut cx, &calls);
}

#[test]
fn existing_tab_picker_create_skips_tab_creation() {
    let (host, mut cx, worker, calls) = setup(PickerPlans::all_ok());
    assert_eq!(
        open_picker(&host, &mut cx, AppPickerTarget::existing_tab(TAB)).0,
        Delivery::Accepted
    );
    let (delivery, _) = submit_entry(&host, &mut cx, SAMPLE);
    assert_eq!(delivery, Delivery::Accepted, "case=submit");
    let _ = wait_call(&mut cx, &calls);
    host.update(&mut cx, |host, _| {
        host.test_ingest_directory(&worker, &directory(&[(NEW_IID, SAMPLE)]));
    });
    let call = pump_and_wait_call(&host, &mut cx, &calls);
    let PickerCall::PlacementAttach(request) = call else {
        panic!("expected attach, got {call:?}");
    };
    assert_eq!(request.tab, TAB, "case=existing-tab");
    assert_eq!(request.instance, NEW_IID, "case=instance");
    assert_no_call(&mut cx, &calls);
    host.update(&mut cx, |host, _| {
        host.test_ingest_workspace(
            &worker,
            &workspace_with_tabs(vec![tab(
                TAB,
                "Tab",
                vec![placement(NEW_PLACEMENT, NEW_IID)],
            )]),
        );
    });
    let frame = pump_until_picker_closed(&host, &mut cx);
    assert_eq!(
        *picker_frame(&frame),
        AppPickerFrame::Closed,
        "case=created-closes"
    );
}

#[test]
fn typed_create_failure_keeps_picker_open_with_stable_code_and_forgets() {
    let (release_tx, release_rx) = watch::channel(false);
    let plans = PickerPlans {
        instance: InstancePlan::Gated {
            response: InstanceCreateResponse::Error(InstanceError::UnknownApp),
            release: release_rx,
        },
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, worker, calls) = setup(plans);
    assert_eq!(
        open_picker(&host, &mut cx, AppPickerTarget::existing_tab(TAB)).0,
        Delivery::Accepted
    );
    let (delivery, _) = submit_entry(&host, &mut cx, SAMPLE);
    assert_eq!(delivery, Delivery::Accepted, "case=submit");
    let create_id = host
        .read_with(&cx, |host, _| host.picker_create_id(&worker))
        .expect("tracked id");
    let _ = wait_call(&mut cx, &calls);
    release_tx.send(true).expect("release sender waits");
    let frame = wait_picker_error("typed", &host, &mut cx, "app.unknown_app");
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if !dialog.pending()),
        "case=picker-stays-open"
    );
    assert!(
        !host.read_with(&cx, |host, _| host.has_picker_create(&worker)),
        "case=host-cleared"
    );
    assert!(
        host.read_with(&cx, |host, _| host
            .session_create_state(&worker, create_id)
            .is_none()),
        "case=failed-create-forgotten"
    );
}

#[test]
fn malformed_and_transport_create_outcomes_are_conservative_unknown() {
    for (case, instance) in [
        ("malformed", InstancePlan::Malformed),
        ("reset", InstancePlan::Reset),
    ] {
        let plans = PickerPlans {
            instance,
            ..PickerPlans::all_ok()
        };
        let (host, mut cx, worker, _calls) = setup(plans);
        assert_eq!(
            open_picker(&host, &mut cx, AppPickerTarget::existing_tab(TAB)).0,
            Delivery::Accepted,
            "case={case}:open"
        );
        let (delivery, _) = submit_entry(&host, &mut cx, SAMPLE);
        assert_eq!(delivery, Delivery::Accepted, "case={case}:submit");
        let frame = wait_picker_error(case, &host, &mut cx, "app.outcome_unknown");
        assert!(
            matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if !dialog.pending()),
            "case={case}:open-not-pending"
        );
        assert!(
            !host.read_with(&cx, |host, _| host.has_picker_create(&worker)),
            "case={case}:untracked"
        );
    }
}

#[test]
fn attach_rejection_maps_workspace_error_and_closes_instance_once() {
    let plans = PickerPlans {
        attach: WorkspacePlan::Error(WorkspaceError::DuplicateAttachment),
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, worker, calls) = setup(plans);
    assert_eq!(
        open_picker(&host, &mut cx, AppPickerTarget::existing_tab(TAB)).0,
        Delivery::Accepted
    );
    assert_eq!(submit_entry(&host, &mut cx, SAMPLE).0, Delivery::Accepted);
    let _ = wait_call(&mut cx, &calls);
    host.update(&mut cx, |host, _| {
        host.test_ingest_directory(&worker, &directory(&[(NEW_IID, SAMPLE)]));
    });
    let call = pump_and_wait_call(&host, &mut cx, &calls);
    assert!(
        matches!(call, PickerCall::PlacementAttach(_)),
        "case=attach-call"
    );
    let close = pump_and_wait_call(&host, &mut cx, &calls);
    let PickerCall::InstanceClose(request) = close else {
        panic!("expected instance.close, got {close:?}");
    };
    assert_eq!(request.iid, NEW_IID, "case=close-instance");
    let frame = wait_picker_error("attach", &host, &mut cx, "app.duplicate_attachment");
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if !dialog.pending()),
        "case=picker-open-after-attach-failure"
    );
}

#[test]
fn connection_loss_during_attach_close_keeps_typed_attach_code() {
    let (release_tx, release_rx) = watch::channel(false);
    let plans = PickerPlans {
        attach: WorkspacePlan::Error(WorkspaceError::DuplicateAttachment),
        close: ClosePlan::Silent {
            release: release_rx,
        },
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, worker, calls, id) = pending_host(plans);
    ingest_directory_for(&host, &mut cx, &worker);
    let attach = pump_and_wait_call(&host, &mut cx, &calls);
    assert!(
        matches!(attach, PickerCall::PlacementAttach(_)),
        "case=attach-call"
    );
    let close = pump_and_wait_call(&host, &mut cx, &calls);
    assert!(
        matches!(close, PickerCall::InstanceClose(_)),
        "case=close-call"
    );
    let worker_peer = peer(71);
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
    assert!(
        matches!(
            picker_frame(&frame),
            AppPickerFrame::Open(dialog)
                if dialog.error() == Some("app.duplicate_attachment") && !dialog.pending()
        ),
        "case=typed-attach-code-on-loss: {:?}",
        picker_frame(&frame)
    );
    assert!(
        !host.read_with(&cx, |host, _| host.has_picker_create(&worker)),
        "case=tracking-cleared"
    );
    assert!(
        host.read_with(&cx, |host, _| host
            .session_create_state(&worker, id)
            .is_none()),
        "case=loss-forgets-create"
    );
    if release_tx.send(true).is_err() {
        // The close call task is gone; the release is only cleanup.
    }
}

fn pending_host(
    plans: PickerPlans,
) -> (
    Entity<DeckHost<MemoryConn>>,
    VisualTestContext,
    lattice_deck_model::WorkerId,
    Receiver<PickerCall>,
    lattice_deck_session::CreateId,
) {
    let (host, mut cx, worker, calls) = setup(plans);
    assert_eq!(
        open_picker(&host, &mut cx, AppPickerTarget::existing_tab(TAB)).0,
        Delivery::Accepted
    );
    let (delivery, _) = submit_entry(&host, &mut cx, SAMPLE);
    assert_eq!(delivery, Delivery::Accepted);
    let id = host
        .read_with(&cx, |host, _| host.picker_create_id(&worker))
        .expect("tracked id");
    let _ = wait_call(&mut cx, &calls);
    (host, cx, worker, calls, id)
}

#[test]
fn duplicate_submit_while_pending_is_refused_without_second_call() {
    let (release_tx, release_rx) = watch::channel(false);
    let plans = PickerPlans {
        instance: InstancePlan::Silent {
            release: release_rx,
        },
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, _worker, calls, _id) = pending_host(plans);
    let (delivery, frame) = submit_entry(&host, &mut cx, SAMPLE);
    assert_eq!(delivery, Delivery::Refused, "case=duplicate-refused");
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if dialog.pending()),
        "case=still-pending"
    );
    assert_no_call(&mut cx, &calls);
    release_tx.send(true).expect("release sender waits");
}

#[test]
fn rebind_fails_picker_create_conservatively_and_never_retries() {
    let (release_tx, release_rx) = watch::channel(false);
    let plans = PickerPlans {
        instance: InstancePlan::Silent {
            release: release_rx,
        },
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, worker, calls, id) = pending_host(plans);
    let (new_rpc, new_calls) = spawn_scripted(PickerPlans::all_ok());
    host.update(&mut cx, |host, cx| {
        host.bind(peer(71), new_rpc, cx);
    });
    cx.run_until_parked();
    let frame = wait_picker_error("rebind", &host, &mut cx, "app.outcome_unknown");
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if !dialog.pending()),
        "case=rebind-clears-pending"
    );
    assert!(
        host.read_with(&cx, |host, _| host
            .session_create_state(&worker, id)
            .is_none()),
        "case=rebind-forgets-create"
    );
    assert_no_call(&mut cx, &new_calls);
    assert_no_call(&mut cx, &calls);
    if release_tx.send(true).is_err() {
        // The old call task is gone; the release is only thread cleanup.
    }
}

#[test]
fn connection_close_fails_picker_create_conservatively() {
    let (release_tx, release_rx) = watch::channel(false);
    let plans = PickerPlans {
        instance: InstancePlan::Silent {
            release: release_rx,
        },
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, worker, _calls, id) = pending_host(plans);
    let worker_peer = peer(71);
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
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if dialog.error() == Some("app.outcome_unknown") && !dialog.pending()),
        "case=close-error"
    );
    assert!(
        host.read_with(&cx, |host, _| host
            .session_create_state(&worker, id)
            .is_none()),
        "case=close-forgets-create"
    );
    if release_tx.send(true).is_err() {
        // The released receiver is already gone.
    }
}

#[test]
fn core_link_loss_fails_picker_create_conservatively() {
    let (release_tx, release_rx) = watch::channel(false);
    let plans = PickerPlans {
        instance: InstancePlan::Silent {
            release: release_rx,
        },
        ..PickerPlans::all_ok()
    };
    let (host, mut cx, worker, _calls, id) = pending_host(plans);
    let worker_peer = peer(71);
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
    assert!(
        matches!(picker_frame(&frame), AppPickerFrame::Open(dialog) if dialog.error() == Some("app.outcome_unknown") && !dialog.pending()),
        "case=core-loss-error"
    );
    assert!(
        host.read_with(&cx, |host, _| host
            .session_create_state(&worker, id)
            .is_none()),
        "case=core-loss-forgets-create"
    );
    if release_tx.send(true).is_err() {
        // The released receiver is already gone.
    }
}

#[test]
fn offline_submit_is_refused_with_app_offline_and_sends_nothing() {
    let (host, mut cx, _worker, calls) = setup(PickerPlans::all_ok());
    assert_eq!(
        open_picker(&host, &mut cx, AppPickerTarget::existing_tab(TAB)).0,
        Delivery::Accepted
    );
    let worker_peer = peer(71);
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
    let (delivery, frame) = submit_entry(&host, &mut cx, SAMPLE);
    assert_eq!(delivery, Delivery::Refused, "case=refused");
    assert!(
        matches!(
            picker_frame(&frame),
            AppPickerFrame::Open(dialog) if dialog.error() == Some("app.offline") && !dialog.pending()
        ),
        "case=offline-code"
    );
    assert_no_call(&mut cx, &calls);
}

#[test]
fn opening_without_worker_or_target_is_refused() {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let (host, mut cx) = open(test_host(io, Vec::new(), None));
    let (delivery, frame) = open_picker(&host, &mut cx, AppPickerTarget::new_tab(SESSION));
    assert_eq!(delivery, Delivery::Refused, "case=no-worker");
    assert_eq!(*picker_frame(&frame), AppPickerFrame::Closed, "case=closed");

    let (host, mut cx, _worker, _calls) = setup(PickerPlans::all_ok());
    let (delivery, frame) = open_picker(&host, &mut cx, AppPickerTarget::new_tab("absent"));
    assert_eq!(delivery, Delivery::Refused, "case=no-target");
    assert_eq!(*picker_frame(&frame), AppPickerFrame::Closed, "case=closed");
}

#[cfg(feature = "test-apps")]
fn wait_demo_workspace(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> ShellFrame {
    let initial = wait(
        "demo-initial",
        || shown(host, cx),
        |frame| {
            frame.projects_confirmed()
                && frame
                    .workspace()
                    .selected_session()
                    .is_some_and(|session| !session.tabs().is_empty())
        },
    );
    assert_eq!(
        initial
            .workspace()
            .selected_session()
            .map(|session| session.id()),
        Some(SESSION),
        "case=demo-session"
    );
    assert_eq!(
        open_picker(host, cx, AppPickerTarget::new_tab(SESSION)).0,
        Delivery::Accepted,
        "case=open"
    );
    initial
}

#[cfg(feature = "test-apps")]
fn submit_sample_when_provisioned(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> ShellFrame {
    // The worker provisions the offered sample package asynchronously; retry
    // while it still answers unknown_app.
    assert_eq!(submit_entry(host, cx, SAMPLE).0, Delivery::Accepted);
    let mut retries = 0_u32;
    loop {
        let frame = shown(host, cx);
        match picker_frame(&frame) {
            AppPickerFrame::Closed => return frame,
            AppPickerFrame::Open(dialog) if dialog.error() == Some("app.unknown_app") => {
                assert!(retries < 1000, "case=provisioning never completed");
                retries += 1;
                thread::sleep(ROUND_SLEEP);
                cx.run_until_parked();
                assert_eq!(submit_entry(host, cx, SAMPLE).0, Delivery::Accepted);
            }
            AppPickerFrame::Open(dialog) if dialog.pending() => {
                thread::sleep(ROUND_SLEEP);
            }
            other => panic!("case=unexpected-picker-state {other:?}"),
        }
    }
}

#[cfg(feature = "test-apps")]
fn wait_sample_rendered(
    host: &Entity<DeckHost<MemoryConn>>,
    cx: &mut VisualTestContext,
) -> ShellFrame {
    wait(
        "demo-rendered",
        || shown(host, cx),
        |frame| {
            frame
                .workspace()
                .active_tab()
                .and_then(|tab| tab.placements().first())
                .is_some_and(|placement| {
                    matches!(
                        placement.content(),
                        PlacementContent::Ready { app, .. } if app == SAMPLE
                    )
                })
        },
    )
}

#[cfg(feature = "test-apps")]
#[test]
fn demo_worker_picker_creates_renders_and_closes_sample_instance() {
    use lattice_deck_model::WorkerId;

    let (deck, _probe) = connect();
    let (host, mut cx) = open(deck);
    let worker: WorkerId = worker_of(NodeId::from_bytes(WORKER_NODE));
    let _initial = wait_demo_workspace(&host, &mut cx);
    let created = submit_sample_when_provisioned(&host, &mut cx);
    assert!(
        created
            .workspace()
            .selected_session()
            .is_some_and(|session| session.tabs().len() == 2),
        "case=created-tab-confirmed"
    );
    assert!(
        !host.read_with(&cx, |host, _| host.has_picker_create(&worker)),
        "case=tracking-cleared"
    );
    let rendered = wait_sample_rendered(&host, &mut cx);
    assert!(
        rendered.workspace().active_tab().is_some_and(|tab| {
            tab.placements().iter().any(|placement| {
                matches!(
                    placement.content(),
                    PlacementContent::Ready { app, .. } if app == SAMPLE
                )
            })
        }),
        "case=sample-placement-ready"
    );
}

#[test]
fn shipping_picker_entry_creates_a_terminal_instance() {
    let (rpc, calls) = spawn_scripted(PickerPlans::all_ok());
    let worker_peer = peer(73);
    let (host, mut cx, worker) = connected_host_with_entries(worker_peer, rpc, None);
    assert_eq!(
        open_picker(&host, &mut cx, AppPickerTarget::new_tab(SESSION)).0,
        Delivery::Accepted,
        "case=open"
    );
    let frame = shown(&host, &mut cx);
    let AppPickerFrame::Open(dialog) = picker_frame(&frame) else {
        panic!("case=open-frame");
    };
    assert!(
        dialog.entries().contains(&AppPickerEntry::new(
            lattice_terminal_package::APP_ID,
            "Terminal"
        )),
        "case=terminal-entry"
    );
    let (delivery, _frame) = submit_entry(&host, &mut cx, lattice_terminal_package::APP_ID);
    assert_eq!(delivery, Delivery::Accepted, "case=submit-terminal");
    let call = wait_call(&mut cx, &calls);
    let PickerCall::InstanceCreate(request) = call else {
        panic!("expected instance.create, got {call:?}");
    };
    assert_eq!(request.app, lattice_terminal_package::APP_ID, "case=app");
    assert_eq!(request.project, PROJECT_A, "case=project");
    assert!(host.read_with(&cx, |host, _| host.has_picker_create(&worker)));
}
