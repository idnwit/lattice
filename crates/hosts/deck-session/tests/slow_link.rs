//! A real deck session and a real worker app service over a link that delays
//! every byte by half a 300 ms round trip. Input must all arrive, and leave
//! the deck without waiting for earlier answers (WH-46, WH-47).
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::future::poll_fn;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::thread;
use std::time::{Duration, Instant};

use common::{Deck, IID, Task, demo_session, iid, notice_of, poll_tasks, press, shown_count};
use lattice_app_host::{AppHost, AppPackage};
use lattice_app_service::AppService;
use lattice_demo_common::{KEY_INCREMENT, decode_demo_state};
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry,
};
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{INTENT_CHANNEL_ID, Incoming, MethodRouter, RpcConn};
use lattice_sync_state::encode_node;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::instance_state_stream_name;
use tokio::sync::mpsc;

/// Half of the 300 ms round trip.
const ONE_WAY: Duration = Duration::from_millis(150);
/// Chunks one direction of one stream may hold in flight on the link.
const IN_FLIGHT_CHUNKS: usize = 65_536;

enum Segment {
    Data(Vec<u8>),
    Finish,
    Reset,
}

/// Resolves once `due` has passed; the harness polls every task in a loop.
async fn until(due: Instant) {
    poll_fn(|_| {
        if Instant::now() >= due {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// The two tasks carrying one stream direction across the link.
fn pipe(mut from: MemoryRecvStream, mut to: MemorySendStream) -> [Task; 2] {
    let (queue, mut queued) = mpsc::channel(IN_FLIGHT_CHUNKS);
    let read: Task = Box::pin(async move {
        let mut buf = vec![0_u8; 65_536];
        loop {
            let segment = match from.read(&mut buf).await {
                Ok(Some(len)) => Segment::Data(buf.get(..len).expect("read len").to_vec()),
                Ok(None) => Segment::Finish,
                Err(_) => Segment::Reset,
            };
            let last = !matches!(segment, Segment::Data(_));
            let sent = queue.send((Instant::now() + ONE_WAY, segment)).await;
            if sent.is_err() || last {
                return;
            }
        }
    });
    let write: Task = Box::pin(async move {
        while let Some((due, segment)) = queued.recv().await {
            until(due).await;
            let done = match segment {
                Segment::Data(bytes) => to.write_all(&bytes).await.is_err(),
                // A closed peer half already ended the direction.
                Segment::Finish => to.finish().is_ok() || true,
                Segment::Reset => to.reset().is_ok() || true,
            };
            if done {
                return;
            }
        }
    });
    [read, write]
}

/// A link between a deck connection and a worker connection.
struct SlowLink {
    tasks: Vec<Task>,
    streams: mpsc::Receiver<[Task; 2]>,
}

fn forward(from: MemoryConn, to: MemoryConn, pipes: mpsc::Sender<[Task; 2]>) -> Task {
    Box::pin(async move {
        while let Ok((from_send, from_recv)) = from.accept_bi().await {
            let Ok((to_send, to_recv)) = to.open_bi().await else {
                return;
            };
            for direction in [pipe(from_recv, to_send), pipe(to_recv, from_send)] {
                if pipes.send(direction).await.is_err() {
                    return;
                }
            }
        }
    })
}

impl SlowLink {
    /// The link plus the deck's and the worker's connection ends.
    fn new() -> (Self, RpcConn<MemoryConn>, RpcConn<MemoryConn>) {
        let node = |byte| NodeId::from_bytes([byte; 32]);
        let (deck, left) = conn_pair(node(1), node(2)).expect("deck pair");
        let (right, worker) = conn_pair(node(1), node(2)).expect("worker pair");
        let (pipes, streams) = mpsc::channel(64);
        let tasks = vec![
            forward(left.clone(), right.clone(), pipes.clone()),
            forward(right, left, pipes),
        ];
        (
            Self { tasks, streams },
            RpcConn::new(deck),
            RpcConn::new(worker),
        )
    }

    fn step(&mut self) {
        while let Ok(pipes) = self.streams.try_recv() {
            self.tasks.extend(pipes);
        }
        poll_tasks(&mut self.tasks);
    }
}

struct Worker {
    service: AppService,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>) -> Self {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let runner = engine.compile_runner(RUNNER_COMPONENT).expect("runner");
        let mut host = AppHost::new().expect("host");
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
        let service = AppService::new(host);
        let mut methods = MethodRouter::new();
        service.register(&mut methods);
        let (sink, incoming) = mpsc::channel(64);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if sink.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            service,
            methods: Rc::new(methods),
            incoming,
            tasks: vec![accept],
        }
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
                    let task = self.channel(channel);
                    self.tasks.push(task);
                }
            }
        }
        self.service.pump().expect("service pump");
    }

    fn channel(
        &mut self,
        channel: lattice_rpc::Channel<MemorySendStream, MemoryRecvStream>,
    ) -> Task {
        if channel.channel_id() == INTENT_CHANNEL_ID {
            let served = self.service.accept_intents(channel);
            return Box::pin(async move {
                drop(served.await);
            });
        }
        let driver = self.service.accept_sync(channel).expect("sync channel");
        Box::pin(async move {
            drop(driver.serve().await);
        })
    }

    /// Increments the worker has applied.
    fn count(&self) -> f64 {
        let stream = instance_state_stream_name(&iid());
        let node = self.service.host().owner().state(&stream).expect("state");
        decode_demo_state(&encode_node(node))
            .expect("demo state")
            .count()
    }
}

struct World {
    deck: Deck,
    deck_tasks: Vec<Task>,
    link: SlowLink,
    worker: Worker,
}

impl World {
    /// A connected world whose viewer shows the initial state.
    fn new() -> Self {
        let (link, deck_rpc, worker_rpc) = SlowLink::new();
        let mut world = Self {
            deck: demo_session(deck_rpc),
            deck_tasks: Vec::new(),
            link,
            worker: Worker::new(worker_rpc),
        };
        assert!(
            world.run_for(Duration::from_secs(20), |world| {
                shown_count(&world.deck).as_deref() == Some("Count: 0")
            }),
            "case=ready"
        );
        world
    }

    fn step(&mut self) {
        self.deck_tasks.extend(
            self.deck
                .take_tasks()
                .into_iter()
                .map(|task| -> Task { task }),
        );
        poll_tasks(&mut self.deck_tasks);
        self.link.step();
        self.worker.step();
        self.link.step();
        poll_tasks(&mut self.deck_tasks);
        self.deck.pump();
    }

    /// Steps until `done` or `limit`; returns whether `done` held.
    fn run_for(&mut self, limit: Duration, mut done: impl FnMut(&Self) -> bool) -> bool {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            self.step();
            if done(self) {
                return true;
            }
            thread::sleep(Duration::from_micros(100));
        }
        false
    }

    fn press(&mut self) {
        self.deck.input(press(KEY_INCREMENT)).expect("press");
        // The host runs new tasks right after input.
        self.step();
    }

    /// Waits for `sent` increments to show, then reports what arrived.
    fn expect_all(&mut self, case: &str, sent: u32, limit: Duration) {
        let want = format!("Count: {sent}");
        let start = Instant::now();
        let shown = self.run_for(limit, |world| {
            shown_count(&world.deck).as_deref() == Some(want.as_str())
        });
        let delivered = self.worker.count();
        eprintln!(
            "case={case} instance={IID} delivered={delivered}/{sent} after={:?}",
            start.elapsed()
        );
        assert!(shown, "case={case} delivered={delivered}/{sent}");
        assert!(notice_of(&self.deck).is_none(), "case={case} no notice");
    }
}

#[test]
fn a_burst_of_two_thousand_inputs_arrives_whole() {
    let mut world = World::new();
    for _ in 0..2_000 {
        world.deck.input(press(KEY_INCREMENT)).expect("press");
    }
    world.expect_all("burst", 2_000, Duration::from_secs(60));
}

#[test]
fn sixty_inputs_a_second_all_arrive_one_round_trip_behind() {
    let mut world = World::new();
    let gap = Duration::from_micros(16_667);
    let start = Instant::now();
    for n in 0..180_u32 {
        world.press();
        world.run_for((gap * (n + 1)).saturating_sub(start.elapsed()), |_| false);
    }
    // One round trip of echo plus slack for a loaded machine.
    world.expect_all("sustained", 180, Duration::from_millis(900));
}

#[test]
fn inputs_do_not_wait_for_earlier_answers() {
    let mut world = World::new();
    for _ in 0..10 {
        world.press();
    }
    // One at a time would take ten round trips.
    world.expect_all("pipelined", 10, Duration::from_millis(1_200));
}
