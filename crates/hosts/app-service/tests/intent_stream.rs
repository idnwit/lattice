//! Intent channels over an in-memory connection with the real demo runner.
//! One thread polls every future with a no-op waker, so runs are bounded.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use lattice_app_host::{AppHost, AppPackage, RunnerDriver, RunnerFactory};
use lattice_app_service::AppService;
use lattice_demo_common::decode_demo_state;
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry,
};
use lattice_link_contract::NodeId;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{ChannelReader, ChannelWriter, INTENT_CHANNEL_ID, Incoming, RpcConn};
use lattice_sync_state::encode_node;
use lattice_wasm_engine::{CompiledRunner, EngineLimits, WasmEngine, WasmEngineError};
use lattice_wasm_runtime::{
    IntentFrame, IntentReply, IntentResult, PROC_HOST_QUEUE_LEN, ProcessEvent, encode_intent_result,
};
use lattice_workspace::{InstanceId, instance_state_stream_name};
use tokio::sync::{mpsc, oneshot};

const IID: &str = "0123456789abcdef0123456789abcdef";
const OTHER_IID: &str = "fedcba9876543210fedcba9876543210";

type Task = Pin<Box<dyn Future<Output = ()>>>;

/// The real demo runner plus a process-event export that changes nothing,
/// so process events occupy the instance FIFO. Every export that takes a
/// FIFO place is logged in order.
struct Logging {
    inner: Box<dyn RunnerDriver>,
    state: Vec<u8>,
    after_event: bool,
    log: SyncSender<char>,
}

impl RunnerDriver for Logging {
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.inner.init(params)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.inner.load(state)
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        self.after_event = false;
        self.log.try_send('i').expect("log room");
        self.inner.intent(method, payload)
    }

    fn process_event(&mut self, _event: &ProcessEvent) -> Result<(), WasmEngineError> {
        self.after_event = true;
        self.log.try_send('e').expect("log room");
        Ok(())
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        if !self.after_event {
            self.state = self.inner.state()?;
        }
        Ok(self.state.clone())
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        self.inner.start_transaction_succeeded()
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        self.inner.start_transaction_failed()
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.inner.finish_intent_transaction()
    }

    fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn is_dead(&self) -> bool {
        self.inner.is_dead()
    }
}

struct LoggingFactory {
    inner: CompiledRunner,
    log: SyncSender<char>,
}

impl RunnerFactory for LoggingFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(Logging {
            inner: self.inner.instantiate_runner()?,
            state: Vec::new(),
            after_event: false,
            log: self.log.clone(),
        }))
    }
}

fn iid() -> InstanceId {
    InstanceId::new(IID).expect("valid iid")
}

struct World {
    service: AppService,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    client: Arc<RpcConn<MemoryConn>>,
    tasks: Vec<Task>,
    log: Receiver<char>,
}

/// The deck end of one intent channel, its write and read halves as tasks.
struct Deck {
    frames: mpsc::Sender<Option<IntentFrame>>,
    replies: mpsc::Receiver<IntentReply>,
}

async fn write_frames(
    mut writer: ChannelWriter<MemorySendStream>,
    mut frames: mpsc::Receiver<Option<IntentFrame>>,
) {
    while let Some(Some(frame)) = frames.recv().await {
        writer.write_postcard(&frame).await.expect("write frame");
    }
    writer.finish().expect("finish");
}

async fn read_replies(
    mut reader: ChannelReader<MemoryRecvStream>,
    replies: mpsc::Sender<IntentReply>,
) {
    while let Ok(Some(reply)) = reader.read_postcard().await {
        if replies.send(reply).await.is_err() {
            return;
        }
    }
}

impl World {
    fn new() -> Self {
        let node = |byte| NodeId::from_bytes([byte; 32]);
        let (client, worker) = conn_pair(node(1), node(2)).expect("pair");
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let runner = engine.compile_runner(RUNNER_COMPONENT).expect("runner");
        let mut host = AppHost::new().expect("host");
        let (log_sink, log) = sync_channel(4_096);
        let runner = LoggingFactory {
            inner: runner,
            log: log_sink,
        };
        host.register_package(AppPackage {
            app_id: APP_ID.to_owned(),
            package_id: CANONICAL_PACKAGE_ID.to_owned(),
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
            runner_factory: Arc::new(runner),
            process_using: false,
            queries: Vec::new(),
        })
        .expect("package");
        host.start_instance(APP_ID, iid(), 1).expect("start");
        let (sink, incoming) = mpsc::channel(64);
        let worker = RpcConn::new(worker);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = worker.accept().await {
                if sink.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            service: AppService::new(host),
            incoming,
            client: Arc::new(RpcConn::new(client)),
            tasks: vec![accept],
            log,
        }
    }

    fn open(&mut self) -> Deck {
        let (frames, queued) = mpsc::channel(4_096);
        let (sink, replies) = mpsc::channel(4_096);
        let (opened, mut halves) = oneshot::channel();
        let client = Arc::clone(&self.client);
        self.tasks.push(Box::pin(async move {
            let channel = client.open_channel(INTENT_CHANNEL_ID).await.expect("open");
            drop(opened.send(channel.split()));
        }));
        let (writer, reader) = self.wait("open", |_| halves.try_recv().ok());
        self.tasks.push(Box::pin(write_frames(writer, queued)));
        self.tasks.push(Box::pin(read_replies(reader, sink)));
        Deck { frames, replies }
    }

    fn step(&mut self) {
        self.deliver();
        self.service.pump().expect("pump");
    }

    /// Moves traffic up to the service without running any of it.
    fn deliver(&mut self) {
        let mut cx = Context::from_waker(Waker::noop());
        self.tasks
            .retain_mut(|task| task.as_mut().poll(&mut cx) == Poll::Pending);
        while let Ok(Incoming::Channel(channel)) = self.incoming.try_recv() {
            let served = self.service.accept_intents(channel);
            self.tasks.push(Box::pin(async move {
                drop(served.await);
            }));
        }
    }

    fn wait<T>(&mut self, case: &str, mut ready: impl FnMut(&Self) -> Option<T>) -> T {
        for _ in 0..50_000 {
            self.step();
            if let Some(value) = ready(self) {
                return value;
            }
            thread::sleep(Duration::from_micros(20));
        }
        panic!("case={case} timed out");
    }

    fn replies(&mut self, deck: &mut Deck, count: usize) -> Vec<IntentReply> {
        let mut replies = Vec::new();
        self.wait("replies", |_| {
            while let Ok(reply) = deck.replies.try_recv() {
                replies.push(reply);
            }
            (replies.len() >= count).then_some(())
        });
        replies
    }

    fn count(&self) -> f64 {
        let stream = instance_state_stream_name(&iid());
        let node = self.service.host().owner().state(&stream).expect("state");
        decode_demo_state(&encode_node(node))
            .expect("demo state")
            .count()
    }
}

fn frame(target: &str, action: &str) -> Option<IntentFrame> {
    let method = format!("app.{APP_ID}.{target}.{action}");
    Some(IntentFrame::new(method, Vec::new()))
}

fn served(result: &IntentResult) -> IntentReply {
    IntentReply::Served(encode_intent_result(result))
}

#[test]
fn replies_follow_frame_order_and_unserved_keeps_the_channel_wh_106_wh_108() {
    let mut world = World::new();
    let mut deck = world.open();
    for next in [
        frame(IID, "increment"),
        frame(OTHER_IID, "increment"),
        frame(IID, "increment"),
    ] {
        deck.frames.try_send(next).expect("queue");
    }
    let ok = served(&IntentResult::Ok);
    assert_eq!(
        world.replies(&mut deck, 3),
        [ok.clone(), IntentReply::Unserved, ok],
        "case=order"
    );
    assert_eq!(world.count(), 2.0, "case=applied");
}

#[test]
fn many_channels_wait_for_fifo_places_and_lose_nothing_wh_115_wh_116() {
    let mut world = World::new();
    // Eight windows are twice what the whole instance FIFO holds.
    let mut decks: Vec<Deck> = (0..8).map(|_| world.open()).collect();
    for deck in &decks {
        for _ in 0..100 {
            deck.frames
                .try_send(frame(IID, "increment"))
                .expect("queue");
        }
    }
    // Each window reaches the service's queue but is not yet collected.
    for _ in 0..200 {
        world.deliver();
    }
    // Process events take every place, so the stream intents must wait.
    for _ in 0..PROC_HOST_QUEUE_LEN {
        world
            .service
            .enqueue_process_event(IID.to_owned(), ProcessEvent::Gap);
    }
    assert!(!world.service.can_accept_process_event(IID), "case=full");
    for deck in &mut decks {
        let replies = world.replies(deck, 100);
        let ok = served(&IntentResult::Ok);
        assert!(replies.iter().all(|reply| *reply == ok), "case=all-served");
    }
    let log: String = world.log.try_iter().collect();
    let want = "e".repeat(PROC_HOST_QUEUE_LEN) + &"i".repeat(800);
    assert_eq!(log, want, "case=events-keep-their-places");
    assert_eq!(world.count(), 800.0, "case=applied");
}

#[test]
fn a_finished_channel_runs_every_frame_without_a_reader_wh_117() {
    let mut world = World::new();
    let mut deck = world.open();
    for _ in 0..200 {
        deck.frames
            .try_send(frame(IID, "increment"))
            .expect("queue");
    }
    deck.frames.try_send(None).expect("finish");
    deck.replies.close();
    world.wait("all-applied", |world| {
        (world.count() == 200.0).then_some(())
    });
}
