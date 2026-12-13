//! Deterministic in-process binding tests.

use std::future::{self, Future};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lattice_link_contract::NodeId;
use lattice_reliable_contract::{
    CloseReason, ReliableConn, ReliableError, ReliableRecvStream, ReliableSendStream,
};
use lattice_rpc::{Channel, ChannelReader, ChannelWriter, Incoming, RpcConn, SYNC_CHANNEL_ID};
use lattice_sync_owner::{
    JOURNAL_LEN, Owner, OwnerError, OwnerInput, REPLICA_QUEUE_LEN, StreamSpec,
};
use lattice_sync_replica::{Phase, RESYNC_MAX_ATTEMPTS, Replica, ReplicaConfig, ReplicaInput};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Registry};
use lattice_sync_wire::{SyncMessage, decode_message, encode_message};
use tokio::sync::mpsc;

use crate::{
    OWNER_COMMAND_QUEUE_LEN, OWNER_EVENT_QUEUE_LEN, OwnerService, ServeEnd, SyncChannelError,
    serve_replica,
};

const STREAM_QUEUE_BOUND: usize = 64;
const CONN_QUEUE_BOUND: usize = 16;
const COMMAND_QUEUE_BOUND: usize = 32;
const TEST_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
enum StreamEvent {
    Data(Vec<u8>),
    Finish,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FakeSendState {
    Open,
    Finished,
    Reset,
}

struct FakeSend {
    tx: mpsc::Sender<StreamEvent>,
    state: FakeSendState,
    drop_delta_seq: Option<u64>,
    fail_writes: bool,
}

impl FakeSend {
    async fn write_now(&mut self, bytes: &[u8]) -> Result<(), ReliableError> {
        if self.state != FakeSendState::Open || self.fail_writes {
            return Err(ReliableError::Closed);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        if self.drop_this_frame(bytes) {
            return Ok(());
        }
        self.tx
            .send(StreamEvent::Data(bytes.to_vec()))
            .await
            .map_err(|_| ReliableError::Closed)
    }

    fn drop_this_frame(&mut self, bytes: &[u8]) -> bool {
        let Some(seq) = self.drop_delta_seq else {
            return false;
        };
        let is_match = bytes
            .get(4..)
            .and_then(|payload| decode_message(payload).ok())
            .is_some_and(
                |message| matches!(message, SyncMessage::Delta { seq: got, .. } if got == seq),
            );
        if is_match {
            self.drop_delta_seq = None;
        }
        is_match
    }
}

impl ReliableSendStream for FakeSend {
    fn write_all(
        &mut self,
        bytes: &[u8],
    ) -> impl Future<Output = Result<(), ReliableError>> + Send {
        self.write_now(bytes)
    }

    fn finish(&mut self) -> Result<(), ReliableError> {
        if self.state != FakeSendState::Open {
            return Err(ReliableError::Closed);
        }
        self.tx
            .try_send(StreamEvent::Finish)
            .map_err(|_| ReliableError::Closed)?;
        self.state = FakeSendState::Finished;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), ReliableError> {
        if self.state != FakeSendState::Open {
            return Err(ReliableError::Closed);
        }
        self.tx
            .try_send(StreamEvent::Reset)
            .map_err(|_| ReliableError::Closed)?;
        self.state = FakeSendState::Reset;
        Ok(())
    }
}

struct FakeRecv {
    rx: mpsc::Receiver<StreamEvent>,
    pending: Vec<u8>,
    fail_reads: bool,
}

impl FakeRecv {
    async fn read_next(&mut self, buf: &mut [u8]) -> Result<Option<usize>, ReliableError> {
        if buf.is_empty() {
            return Ok(Some(0));
        }
        if self.fail_reads {
            return Err(ReliableError::Closed);
        }
        if self.pending.is_empty() {
            match self.rx.recv().await {
                Some(StreamEvent::Data(data)) => self.pending = data,
                Some(StreamEvent::Finish) => return Ok(None),
                Some(StreamEvent::Reset) | None => return Err(ReliableError::Closed),
            }
        }
        let len = self.pending.len().min(buf.len());
        buf[..len].copy_from_slice(&self.pending[..len]);
        self.pending.drain(..len);
        Ok(Some(len))
    }
}

impl ReliableRecvStream for FakeRecv {
    fn read(
        &mut self,
        buf: &mut [u8],
    ) -> impl Future<Output = Result<Option<usize>, ReliableError>> + Send {
        self.read_next(buf)
    }
}

type FakeStreamPair = (FakeSend, FakeRecv);
type TestChannel = Channel<FakeSend, FakeRecv>;

#[derive(Clone)]
struct FakeConn {
    remote: NodeId,
    peer_incoming: SyncSender<FakeStreamPair>,
    incoming_requests: SyncSender<SyncSender<FakeStreamPair>>,
    drop_delta_seq: Option<u64>,
    fail_writes: bool,
    fail_remote_writes: bool,
    fail_reads: bool,
}

impl FakeConn {
    fn open_now(&self) -> Result<FakeStreamPair, ReliableError> {
        let (to_remote_tx, to_remote_rx) = mpsc::channel(STREAM_QUEUE_BOUND);
        let (from_remote_tx, from_remote_rx) = mpsc::channel(STREAM_QUEUE_BOUND);
        let local = (
            FakeSend {
                tx: to_remote_tx,
                state: FakeSendState::Open,
                drop_delta_seq: None,
                fail_writes: self.fail_writes,
            },
            FakeRecv {
                rx: from_remote_rx,
                pending: Vec::new(),
                fail_reads: self.fail_reads,
            },
        );
        let remote = (
            FakeSend {
                tx: from_remote_tx,
                state: FakeSendState::Open,
                drop_delta_seq: self.drop_delta_seq,
                fail_writes: self.fail_remote_writes,
            },
            FakeRecv {
                rx: to_remote_rx,
                pending: Vec::new(),
                fail_reads: false,
            },
        );
        self.peer_incoming
            .send(remote)
            .map_err(|_| ReliableError::Closed)?;
        Ok(local)
    }

    fn accept_now(&self) -> Result<FakeStreamPair, ReliableError> {
        let (reply_tx, reply_rx) = sync_channel(1);
        self.incoming_requests
            .send(reply_tx)
            .map_err(|_| ReliableError::Closed)?;
        reply_rx.recv().map_err(|_| ReliableError::Closed)
    }
}

impl ReliableConn for FakeConn {
    type Send = FakeSend;
    type Recv = FakeRecv;

    fn open_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send {
        future::ready(self.open_now())
    }

    fn accept_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send {
        future::ready(self.accept_now())
    }

    fn remote_id(&self) -> NodeId {
        self.remote
    }

    fn close(&self, _reason: CloseReason) {}
}

fn handoff_broker<T: Send + 'static>(incoming: Receiver<T>) -> SyncSender<SyncSender<T>> {
    let (request_tx, request_rx) = sync_channel::<SyncSender<T>>(CONN_QUEUE_BOUND);
    thread::spawn(move || {
        while let Ok(reply) = request_rx.recv() {
            let Ok(item) = incoming.recv() else {
                break;
            };
            if reply.send(item).is_err() {
                break;
            }
        }
    });
    request_tx
}

fn conn_pair_with_options(
    drop_delta_seq: Option<u64>,
    fail_writes: bool,
    fail_remote_writes: bool,
    fail_reads: bool,
) -> (RpcConn<FakeConn>, RpcConn<FakeConn>) {
    let (a_in_tx, a_in_rx) = sync_channel(CONN_QUEUE_BOUND);
    let (b_in_tx, b_in_rx) = sync_channel(CONN_QUEUE_BOUND);
    let a = FakeConn {
        remote: NodeId::from_bytes([2; 32]),
        peer_incoming: b_in_tx,
        incoming_requests: handoff_broker(a_in_rx),
        drop_delta_seq,
        fail_writes,
        fail_remote_writes,
        fail_reads,
    };
    let b = FakeConn {
        remote: NodeId::from_bytes([1; 32]),
        peer_incoming: a_in_tx,
        incoming_requests: handoff_broker(b_in_rx),
        drop_delta_seq: None,
        fail_writes: false,
        fail_remote_writes: false,
        fail_reads: false,
    };
    (RpcConn::new(a), RpcConn::new(b))
}

fn conn_pair_with_drop(drop_delta_seq: Option<u64>) -> (RpcConn<FakeConn>, RpcConn<FakeConn>) {
    conn_pair_with_options(drop_delta_seq, false, false, false)
}

fn conn_pair() -> (RpcConn<FakeConn>, RpcConn<FakeConn>) {
    conn_pair_with_options(None, false, false, false)
}

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match Pin::as_mut(&mut future).poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    future.poll(&mut context)
}

fn stream_spec(name: &str, incarnation: u64) -> StreamSpec {
    StreamSpec::memory(
        name,
        incarnation,
        1,
        Node::Map(Default::default()),
        Registry::new(),
    )
}

fn owner_with(streams: &[(&str, u64)]) -> Owner {
    let mut owner = Owner::new();
    for (name, incarnation) in streams {
        owner
            .register_stream(stream_spec(name, *incarnation))
            .expect("valid stream spec");
    }
    owner
}

fn batch(text: &str) -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set("value", Node::string(text)),
    )])
}

fn replica(stream: &str) -> Replica {
    Replica::new(ReplicaConfig {
        stream: stream.to_owned(),
        schema_version: 1,
        registry: Registry::new(),
    })
    .expect("valid replica")
}

#[derive(Clone, Copy, Debug, Default)]
struct ServiceStats {
    events: usize,
    outputs: usize,
    channels: usize,
}

enum ServiceCommand {
    Channel(TestChannel),
    Apply {
        stream: String,
        batch: Batch,
        reply: SyncSender<Result<(), OwnerError>>,
    },
    Stats {
        reply: SyncSender<ServiceStats>,
    },
    Stop,
}

struct OwnerHarness {
    commands: SyncSender<ServiceCommand>,
    runner: JoinHandle<Owner>,
    acceptor: JoinHandle<()>,
}

impl OwnerHarness {
    fn apply(&self, stream: &str, batch: Batch) {
        let (reply_tx, reply_rx) = sync_channel(1);
        self.commands
            .send(ServiceCommand::Apply {
                stream: stream.to_owned(),
                batch,
                reply: reply_tx,
            })
            .expect("apply command");
        reply_rx
            .recv_timeout(TEST_TIMEOUT)
            .expect("apply reply")
            .expect("apply batch");
    }

    fn stats(&self) -> ServiceStats {
        let (reply_tx, reply_rx) = sync_channel(1);
        self.commands
            .send(ServiceCommand::Stats { reply: reply_tx })
            .expect("stats command");
        reply_rx.recv_timeout(TEST_TIMEOUT).expect("stats reply")
    }

    fn stop(self) -> Owner {
        self.commands
            .send(ServiceCommand::Stop)
            .expect("stop command");
        let owner = self.runner.join().expect("service runner");
        self.acceptor.join().expect("service acceptor");
        owner
    }
}

fn handle_service_command(
    service: &mut OwnerService,
    drivers: &mut Vec<JoinHandle<Result<(), SyncChannelError>>>,
    command: ServiceCommand,
    totals: &mut ServiceStats,
) -> bool {
    match command {
        ServiceCommand::Channel(channel) => {
            let driver = service
                .accept_channel(channel)
                .expect("accept sync channel");
            drivers.push(thread::spawn(move || block_on(driver.serve())));
            true
        }
        ServiceCommand::Apply {
            stream,
            batch,
            reply,
        } => {
            reply
                .send(service.owner_mut().apply(&stream, &batch))
                .expect("apply response");
            true
        }
        ServiceCommand::Stats { reply } => {
            let mut stats = *totals;
            stats.channels = service.channel_count();
            reply.send(stats).expect("stats response");
            true
        }
        ServiceCommand::Stop => false,
    }
}

fn service_runner(owner: Owner, rx: Receiver<ServiceCommand>) -> Owner {
    let mut service = OwnerService::new(owner);
    let mut drivers = Vec::new();
    let mut totals = ServiceStats::default();
    loop {
        let running = match rx.recv_timeout(Duration::from_millis(1)) {
            Ok(command) => handle_service_command(&mut service, &mut drivers, command, &mut totals),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => true,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => false,
        };
        let pumped = service.pump().expect("service pump");
        totals.events = totals.events.saturating_add(pumped.events);
        totals.outputs = totals.outputs.saturating_add(pumped.outputs);
        if !running {
            break;
        }
    }
    let owner = service.into_owner();
    for driver in drivers {
        match driver.join() {
            // Shutdown intentionally drops the service first; individual driver
            // errors are asserted on the wire tests that cause them.
            Ok(_) | Err(_) => {}
        }
    }
    owner
}

fn start_owner_harness(
    owner: Owner,
    server: RpcConn<FakeConn>,
    channel_count: usize,
) -> OwnerHarness {
    let (command_tx, command_rx) = sync_channel(COMMAND_QUEUE_BOUND);
    let accept_tx = command_tx.clone();
    let acceptor = thread::spawn(move || {
        for _ in 0..channel_count {
            let Ok(Incoming::Channel(channel)) = block_on(server.accept()) else {
                break;
            };
            if accept_tx.send(ServiceCommand::Channel(channel)).is_err() {
                break;
            }
        }
    });
    let runner = thread::spawn(move || service_runner(owner, command_rx));
    OwnerHarness {
        commands: command_tx,
        runner,
        acceptor,
    }
}

fn wait_for_stats(harness: &OwnerHarness, events: usize, outputs: usize) -> ServiceStats {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        let stats = harness.stats();
        if stats.events >= events && stats.outputs >= outputs {
            return stats;
        }
        assert!(Instant::now() < deadline, "timed out waiting for stats");
        thread::yield_now();
    }
}

async fn write_sync(writer: &mut ChannelWriter<FakeSend>, message: &SyncMessage) {
    let bytes = encode_message(message);
    writer
        .write_message(&bytes)
        .await
        .expect("write sync message");
}

async fn read_sync(reader: &mut ChannelReader<FakeRecv>) -> SyncMessage {
    let frame = reader
        .read_message()
        .await
        .expect("read sync frame")
        .expect("sync frame before eof");
    decode_message(&frame).expect("canonical sync frame")
}

fn hello(stream: &str, incarnation: u64, last_seq: u64) -> SyncMessage {
    SyncMessage::Hello {
        stream: stream.to_owned(),
        incarnation,
        schema_version: 1,
        last_seq,
    }
}

fn expect_reset(mut reader: ChannelReader<FakeRecv>, case: &'static str) {
    let (tx, rx) = sync_channel(1);
    thread::spawn(move || {
        let reset = block_on(async {
            for _ in 0..64 {
                match reader.read_message().await {
                    Ok(Some(_)) => {}
                    Ok(None) => return false,
                    Err(_) => return true,
                }
            }
            false
        });
        tx.send(reset).expect("reset result");
    });
    assert!(
        rx.recv_timeout(TEST_TIMEOUT).expect("reset result"),
        "case={case}"
    );
}

fn spawn_replica(
    conn: RpcConn<FakeConn>,
    replica: Replica,
) -> JoinHandle<(Result<ServeEnd, SyncChannelError>, Replica)> {
    thread::spawn(move || {
        let mut replica = replica;
        let result = block_on(serve_replica(&conn, &mut replica));
        (result, replica)
    })
}

#[test]
fn hello_snapshot_delta_sequence_over_real_rpc_framing() {
    let (client, server) = conn_pair();
    let server_thread = thread::spawn(move || {
        block_on(async {
            let Incoming::Channel(channel) = server.accept().await.expect("accept channel") else {
                panic!("case=expected-channel");
            };
            assert_eq!(channel.channel_id(), SYNC_CHANNEL_ID, "case=channel-id");
            let (mut writer, mut reader) = channel.split();
            assert_eq!(read_sync(&mut reader).await, hello("/main", 0, 0));
            write_sync(
                &mut writer,
                &SyncMessage::Snapshot {
                    seq: 7,
                    incarnation: 3,
                    payload: vec![5, 0],
                },
            )
            .await;
            write_sync(
                &mut writer,
                &SyncMessage::Delta {
                    seq: 8,
                    ops: vec![0],
                },
            )
            .await;
        })
    });
    block_on(async {
        let channel = client
            .open_channel(SYNC_CHANNEL_ID)
            .await
            .expect("open sync");
        let (mut writer, mut reader) = channel.split();
        write_sync(&mut writer, &hello("/main", 0, 0)).await;
        assert!(matches!(
            read_sync(&mut reader).await,
            SyncMessage::Snapshot {
                seq: 7,
                incarnation: 3,
                ..
            }
        ));
        assert!(matches!(
            read_sync(&mut reader).await,
            SyncMessage::Delta { seq: 8, .. }
        ));
    });
    server_thread.join().expect("server thread");
}

#[test]
fn noncanonical_postcard_frame_is_reset_even_when_postcard_accepts_it() {
    let (client, server) = conn_pair();
    let owner = owner_with(&[("/main", 7)]);
    let harness = start_owner_harness(owner, server, 1);
    let (mut writer, reader) = block_on(client.open_channel(SYNC_CHANNEL_ID))
        .expect("open sync")
        .split();
    let canonical = encode_message(&hello("/main", 0, 0));
    let mut noncanonical = vec![0x80, 0x00];
    noncanonical.extend_from_slice(&canonical[1..]);
    assert!(
        lattice_rpc::decode_postcard::<SyncMessage>(&noncanonical).is_ok(),
        "case=plain-postcard-accepts-nonminimal-varint"
    );
    assert!(
        decode_message(&noncanonical).is_err(),
        "case=strict-rejects"
    );
    block_on(writer.write_message(&noncanonical)).expect("write noncanonical");
    expect_reset(reader, "noncanonical-reset");
    let owner = harness.stop();
    assert_eq!(owner.tip("/main"), Some(0), "case=owner-survives-reset");
}

#[test]
fn second_hello_wrong_direction_unknown_stream_and_schema_mismatch_reset() {
    let (client, server) = conn_pair();
    let owner = owner_with(&[("/main", 7)]);
    let harness = start_owner_harness(owner, server, 4);
    let (mut second_writer, second_reader) = block_on(client.open_channel(SYNC_CHANNEL_ID))
        .expect("open second-hello channel")
        .split();
    block_on(async {
        write_sync(&mut second_writer, &hello("/main", 0, 0)).await;
        write_sync(&mut second_writer, &hello("/main", 0, 0)).await;
    });
    let (mut wrong_writer, wrong_reader) = block_on(client.open_channel(SYNC_CHANNEL_ID))
        .expect("open wrong-direction channel")
        .split();
    block_on(write_sync(
        &mut wrong_writer,
        &SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![5, 0],
        },
    ));
    let (mut unknown_writer, unknown_reader) = block_on(client.open_channel(SYNC_CHANNEL_ID))
        .expect("open unknown-stream channel")
        .split();
    block_on(write_sync(&mut unknown_writer, &hello("/missing", 0, 0)));
    let (mut schema_writer, schema_reader) = block_on(client.open_channel(SYNC_CHANNEL_ID))
        .expect("open schema-mismatch channel")
        .split();
    block_on(write_sync(
        &mut schema_writer,
        &SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 7,
            schema_version: 2,
            last_seq: 0,
        },
    ));
    expect_reset(second_reader, "second-hello");
    expect_reset(wrong_reader, "wrong-direction");
    expect_reset(unknown_reader, "unknown-stream");
    expect_reset(schema_reader, "schema-mismatch");
    drop(second_writer);
    drop(wrong_writer);
    drop(unknown_writer);
    drop(schema_writer);
    let owner = harness.stop();
    assert_eq!(owner.tip("/main"), Some(0), "case=owner-survives-resets");
}

#[test]
fn two_sync_channels_carry_independent_streams() {
    let (client, server) = conn_pair();
    let owner = owner_with(&[("/a", 11), ("/b", 13)]);
    let harness = start_owner_harness(owner, server, 2);
    let first_conn = RpcConn::new(client.conn().clone());
    let second_conn = RpcConn::new(client.conn().clone());
    let first = spawn_replica(first_conn, replica("/a"));
    let second = spawn_replica(second_conn, replica("/b"));
    wait_for_stats(&harness, 2, 2);
    harness.apply("/a", batch("only-a"));
    harness.apply("/b", batch("only-b"));
    wait_for_stats(&harness, 2, 4);
    harness.stop();
    let (first_end, first_replica) = first.join().expect("first replica");
    let (second_end, second_replica) = second.join().expect("second replica");
    assert_eq!(first_end.expect("first end"), ServeEnd::PeerFinished);
    assert_eq!(second_end.expect("second end"), ServeEnd::PeerFinished);
    let want_a = owner_state_value("only-a");
    let want_b = owner_state_value("only-b");
    assert_eq!(first_replica.state(), Some(&want_a), "case=/a-state");
    assert_eq!(second_replica.state(), Some(&want_b), "case=/b-state");
}

#[test]
fn two_replicas_on_one_stream_converge_through_interleaved_owner_changes() {
    let (client, server) = conn_pair();
    let owner = owner_with(&[("/main", 7)]);
    let harness = start_owner_harness(owner, server, 2);
    let first_conn = RpcConn::new(client.conn().clone());
    let second_conn = RpcConn::new(client.conn().clone());
    let first = spawn_replica(first_conn, replica("/main"));
    let second = spawn_replica(second_conn, replica("/main"));
    wait_for_stats(&harness, 2, 2);
    harness.apply("/main", batch("one"));
    wait_for_stats(&harness, 2, 4);
    harness.apply("/main", batch("two"));
    wait_for_stats(&harness, 2, 6);
    harness.stop();
    let (first_end, first_replica) = first.join().expect("first replica");
    let (second_end, second_replica) = second.join().expect("second replica");
    assert_eq!(first_end.expect("first end"), ServeEnd::PeerFinished);
    assert_eq!(second_end.expect("second end"), ServeEnd::PeerFinished);
    let want = owner_state_value("two");
    assert_eq!(first_replica.watermark(), 2, "case=first-watermark");
    assert_eq!(second_replica.watermark(), 2, "case=second-watermark");
    assert_eq!(first_replica.state(), Some(&want), "case=first-converged");
    assert_eq!(second_replica.state(), Some(&want), "case=second-converged");
}

fn owner_state_value(text: &str) -> Node {
    let mut map = std::collections::BTreeMap::new();
    map.insert("value".to_owned(), Node::string(text));
    Node::Map(map)
}

#[test]
fn reconnect_opens_fresh_channel_and_echoes_retained_resume_point() {
    let (client, server) = conn_pair();
    let owner = owner_with(&[("/main", 7)]);
    let harness = start_owner_harness(owner, server, 1);
    let first = spawn_replica(client, replica("/main"));
    wait_for_stats(&harness, 1, 1);
    harness.apply("/main", batch("one"));
    wait_for_stats(&harness, 1, 2);
    harness.stop();
    let (first_end, replica) = first.join().expect("first replica");
    assert_eq!(first_end.expect("first end"), ServeEnd::PeerFinished);
    assert_eq!(replica.resume_point().incarnation, 7, "case=incarnation");
    assert_eq!(replica.resume_point().watermark, 1, "case=watermark");

    let (reconnect_client, reconnect_server) = conn_pair();
    let echo_server = thread::spawn(move || {
        block_on(async {
            let Incoming::Channel(channel) =
                reconnect_server.accept().await.expect("accept reconnect")
            else {
                panic!("case=expected-reconnect-channel");
            };
            let (mut writer, mut reader) = channel.split();
            assert_eq!(read_sync(&mut reader).await, hello("/main", 7, 1));
            writer.finish().expect("finish echo server");
        })
    });
    let second = spawn_replica(reconnect_client, replica);
    let (_, replica) = second.join().expect("second replica");
    echo_server.join().expect("echo server");
    assert_eq!(replica.phase(), Phase::Idle, "case=closed-phase");
}

fn drain_replica_outputs(replica: &mut Replica) {
    while replica.poll_output().is_some() {}
}

fn failed_replica(stream: &str) -> Replica {
    let mut replica = replica(stream);
    replica.handle(ReplicaInput::ChannelOpened);
    drain_replica_outputs(&mut replica);
    for _ in 0..=RESYNC_MAX_ATTEMPTS {
        replica.handle(ReplicaInput::Frame(encode_message(
            &SyncMessage::Snapshot {
                seq: 0,
                incarnation: 1,
                payload: vec![0xff],
            },
        )));
        drain_replica_outputs(&mut replica);
    }
    assert!(replica.is_failed(), "case=failed-fixture");
    replica
}

#[test]
fn replica_write_error_closes_engine_and_reopen_emits_hello() {
    let (client, _server) = conn_pair_with_options(None, true, false, false);
    let mut replica = replica("/main");
    let write_result = {
        let mut serve = std::pin::pin!(serve_replica(&client, &mut replica));
        poll_once(serve.as_mut())
    };
    assert!(
        matches!(write_result, Poll::Ready(Err(_))),
        "case=write-error-ready"
    );
    assert_eq!(replica.phase(), Phase::Idle, "case=channel-closed");

    assert_replica_reopens_with_hello(replica);
}

fn assert_replica_reopens_with_hello(replica: Replica) {
    let (client, server) = conn_pair();
    let echo_server = thread::spawn(move || {
        block_on(async {
            let Incoming::Channel(channel) = server.accept().await.expect("accept channel") else {
                panic!("case=expected-channel");
            };
            let (mut writer, mut reader) = channel.split();
            assert_eq!(read_sync(&mut reader).await, hello("/main", 0, 0));
            writer.finish().expect("finish echo server");
            assert_eq!(
                reader.read_message().await.expect("read replica finish"),
                None,
                "case=replica-finished"
            );
        })
    });
    let second = spawn_replica(client, replica);
    let (end, replica) = second.join().expect("second replica");
    echo_server.join().expect("echo server");
    assert_eq!(end.expect("second end"), ServeEnd::PeerFinished);
    assert_eq!(replica.phase(), Phase::Idle, "case=second-close");
}

#[test]
fn replica_read_error_closes_engine_and_reopen_emits_hello() {
    let (client, _server) = conn_pair_with_options(None, false, false, true);
    let mut replica = replica("/main");
    let read_result = {
        let mut serve = std::pin::pin!(serve_replica(&client, &mut replica));
        poll_once(serve.as_mut())
    };
    assert!(
        matches!(read_result, Poll::Ready(Err(_))),
        "case=read-error-ready"
    );
    assert_eq!(replica.phase(), Phase::Idle, "case=channel-closed");
    assert_replica_reopens_with_hello(replica);
}

#[test]
fn failed_replica_is_not_reopened() {
    let mut replica = failed_replica("/main");
    let (client, _server) = conn_pair();
    let mut serve = std::pin::pin!(serve_replica(&client, &mut replica));
    assert!(
        matches!(poll_once(serve.as_mut()), Poll::Ready(Ok(ServeEnd::Failed))),
        "case=failed-guard"
    );
}

#[test]
fn owner_and_replica_reconverge_through_binding_after_delta_gap() {
    let (client, server) = conn_pair_with_drop(Some(2));
    let owner = owner_with(&[("/main", 7)]);
    let harness = start_owner_harness(owner, server, 1);
    let replica_thread = spawn_replica(client, replica("/main"));
    wait_for_stats(&harness, 1, 1);
    harness.apply("/main", batch("one"));
    harness.apply("/main", batch("two"));
    harness.apply("/main", batch("three"));
    wait_for_stats(&harness, 2, 5);
    harness.stop();
    let (end, replica) = replica_thread.join().expect("replica thread");
    assert_eq!(end.expect("serve end"), ServeEnd::PeerFinished);
    assert_eq!(replica.phase(), Phase::Idle, "case=phase");
    assert_eq!(replica.watermark(), 3, "case=watermark");
    assert_eq!(replica.incarnation(), 7, "case=incarnation");
    let want = owner_state_value("three");
    assert_eq!(replica.state(), Some(&want), "case=converged");
}

#[test]
fn owner_reset_preempts_queued_output() {
    let (client, server) = conn_pair();
    let client_channel = block_on(client.open_channel(SYNC_CHANNEL_ID)).expect("open sync");
    let (mut client_writer, mut client_reader) = client_channel.split();
    let Incoming::Channel(server_channel) = block_on(server.accept()).expect("accept channel")
    else {
        panic!("case=expected-channel");
    };
    let owner = owner_with(&[("/main", 7)]);
    let mut service = OwnerService::new(owner);
    let driver = service.accept_channel(server_channel).expect("accept sync");
    block_on(write_sync(&mut client_writer, &hello("/main", 0, 0)));

    let mut serve = std::pin::pin!(driver.serve());
    assert!(
        matches!(poll_once(serve.as_mut()), Poll::Pending),
        "case=hello-event-parked-before-output"
    );
    let first = service.pump().expect("first pump");
    assert_eq!(first.events, 1, "case=hello-event");
    assert_eq!(first.outputs, 1, "case=snapshot-routed");
    assert!(service.owner_mut().remove_stream("/main"), "case=remove");
    let second = service.pump().expect("reset pump");
    assert_eq!(second.outputs, 1, "case=reset-routed");

    assert!(
        matches!(poll_once(serve.as_mut()), Poll::Ready(Ok(()))),
        "case=driver-reset"
    );
    assert!(
        block_on(client_reader.read_message()).is_err(),
        "case=reset-before-snapshot"
    );
    let close = service.pump().expect("close pump");
    assert_eq!(close.events, 1, "case=close-event");
    assert_eq!(service.channel_count(), 0, "case=channel-cleaned");
}

#[test]
fn close_cleans_owner_channel_state() {
    let (client, server) = conn_pair();
    let owner = owner_with(&[("/main", 7)]);
    let harness = start_owner_harness(owner, server, 1);
    let (mut writer, mut reader) = block_on(client.open_channel(SYNC_CHANNEL_ID))
        .expect("open sync")
        .split();
    block_on(write_sync(&mut writer, &hello("/main", 0, 0)));
    writer.finish().expect("finish replica side");
    wait_for_stats(&harness, 2, 1);
    assert_eq!(harness.stats().channels, 0, "case=channel-cleaned");
    assert!(matches!(
        block_on(read_sync(&mut reader)),
        SyncMessage::Snapshot { seq: 0, .. }
    ));
    assert_eq!(
        block_on(reader.read_message()).expect("read eof"),
        None,
        "case=owner-finished"
    );
    harness.stop();
}

#[test]
fn owner_write_transport_error_aborts_and_cleans_channel_state() {
    let (client, server) = conn_pair_with_options(None, false, true, false);
    let client_channel = block_on(client.open_channel(SYNC_CHANNEL_ID)).expect("open sync");
    let Incoming::Channel(server_channel) = block_on(server.accept()).expect("accept channel")
    else {
        panic!("case=expected-channel");
    };
    let owner = owner_with(&[("/main", 7)]);
    let mut service = OwnerService::new(owner);
    let driver = service.accept_channel(server_channel).expect("accept sync");
    let (mut client_writer, _client_reader) = client_channel.split();
    block_on(write_sync(&mut client_writer, &hello("/main", 0, 0)));

    let mut serve = std::pin::pin!(driver.serve());
    assert!(
        matches!(poll_once(serve.as_mut()), Poll::Pending),
        "case=hello-forwarded"
    );
    let routed = service.pump().expect("route snapshot");
    assert_eq!(routed.events, 1, "case=hello-event");
    assert_eq!(routed.outputs, 1, "case=snapshot-routed");
    assert_eq!(service.channel_count(), 1, "case=channel-live");
    assert!(
        matches!(poll_once(serve.as_mut()), Poll::Ready(Err(_))),
        "case=write-error"
    );
    let closed = service.pump().expect("close pump");
    assert_eq!(closed.events, 1, "case=abort-event");
    assert_eq!(service.channel_count(), 0, "case=channel-cleaned");
}

fn fill_overflow_output(service: &mut OwnerService) {
    for _ in 0..6 {
        for index in 0..REPLICA_QUEUE_LEN {
            service
                .owner_mut()
                .apply("/main", &batch(&format!("value-{index}")))
                .expect("apply overflow batch");
        }
        service.pump().expect("fill pump");
    }
}

fn spawn_overflow_reader(
    mut reader: ChannelReader<FakeRecv>,
    total_messages: usize,
) -> (JoinHandle<()>, Receiver<Vec<SyncMessage>>) {
    let (done_tx, done_rx) = sync_channel(1);
    let reader_thread = thread::spawn(move || {
        block_on(async move {
            let mut messages = Vec::new();
            while messages.len() < total_messages {
                let Some(frame) = reader.read_message().await.expect("read overflow frame") else {
                    break;
                };
                messages.push(decode_message(&frame).expect("decode overflow frame"));
            }
            done_tx.send(messages).expect("send overflow messages");
            while matches!(reader.read_message().await, Ok(Some(_))) {}
        })
    });
    (reader_thread, done_rx)
}

fn pump_until_overflow_read(
    service: &mut OwnerService,
    done_rx: &Receiver<Vec<SyncMessage>>,
) -> Vec<SyncMessage> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        service.pump().expect("drain pump");
        match done_rx.recv_timeout(Duration::from_millis(1)) {
            Ok(messages) => return messages,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "timed out draining overflow");
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                panic!("case=reader-disconnected")
            }
        }
    }
}

fn assert_overflow_order(messages: &[SyncMessage], total_messages: usize) {
    assert_eq!(messages.len(), total_messages, "case=no-loss");
    assert!(
        matches!(messages[0], SyncMessage::Snapshot { seq: 0, .. }),
        "case=snapshot-first"
    );
    for seq in 1..=6 * REPLICA_QUEUE_LEN as u64 {
        assert!(
            matches!(messages[seq as usize], SyncMessage::Delta { seq: got, .. } if got == seq),
            "case=in-order-seq-{seq}"
        );
    }
}

#[test]
fn parked_output_overflow_is_retried_without_loss_or_reordering() {
    let (client, server) = conn_pair();
    let client_channel = block_on(client.open_channel(SYNC_CHANNEL_ID)).expect("open sync");
    let Incoming::Channel(server_channel) = block_on(server.accept()).expect("accept channel")
    else {
        panic!("case=expected-channel");
    };
    let owner = owner_with(&[("/main", 7)]);
    let mut service = OwnerService::new(owner);
    let driver = service.accept_channel(server_channel).expect("accept sync");
    let channel_id = driver.channel_id();
    service
        .owner_mut()
        .handle(channel_id, OwnerInput::Message(hello("/main", 7, 0)))
        .expect("hello input");
    service.pump().expect("snapshot pump");
    fill_overflow_output(&mut service);

    let (_client_writer, client_reader) = client_channel.split();
    let total_messages = 1 + 6 * REPLICA_QUEUE_LEN;
    let (reader_thread, done_rx) = spawn_overflow_reader(client_reader, total_messages);
    let driver_thread = thread::spawn(move || block_on(driver.serve()));
    let messages = pump_until_overflow_read(&mut service, &done_rx);
    assert_overflow_order(&messages, total_messages);

    assert!(service.owner_mut().remove_stream("/main"), "case=remove");
    service.pump().expect("reset pump");
    driver_thread
        .join()
        .expect("driver thread")
        .expect("driver reset end");
    reader_thread.join().expect("reader thread");
}

#[test]
fn public_bounds_owner_access_and_error_codes_are_stable() {
    assert_eq!(
        OWNER_COMMAND_QUEUE_LEN,
        JOURNAL_LEN + REPLICA_QUEUE_LEN + 1,
        "case=command-bound"
    );
    assert_eq!(
        OWNER_EVENT_QUEUE_LEN,
        RESYNC_MAX_ATTEMPTS as usize + 2,
        "case=event-bound"
    );
    let service = OwnerService::new(Owner::new());
    assert_eq!(service.owner().tip("/missing"), None, "case=owner-access");
    assert_eq!(
        SyncChannelError::ChannelIdExhausted.code(),
        "sync_channel.channel_id_exhausted",
        "case=error-code"
    );
}

#[test]
fn ready_hears_other_channels_while_a_route_is_parked() {
    let (slow_client, slow_server) = conn_pair();
    let _slow_channel = block_on(slow_client.open_channel(SYNC_CHANNEL_ID)).expect("open slow");
    let Incoming::Channel(slow_server_channel) = block_on(slow_server.accept()).expect("accept")
    else {
        panic!("case=expected-channel");
    };
    let mut service = OwnerService::new(owner_with(&[("/main", 7)]));
    // The slow driver is never served, so its route parks once the queue fills.
    let slow_driver = service
        .accept_channel(slow_server_channel)
        .expect("accept slow");
    service
        .owner_mut()
        .handle(
            slow_driver.channel_id(),
            OwnerInput::Message(hello("/main", 7, 0)),
        )
        .expect("hello input");
    service.pump().expect("snapshot pump");
    fill_overflow_output(&mut service);

    let (client, server) = conn_pair();
    let client_channel = block_on(client.open_channel(SYNC_CHANNEL_ID)).expect("open");
    let Incoming::Channel(server_channel) = block_on(server.accept()).expect("accept") else {
        panic!("case=expected-channel");
    };
    let driver = service.accept_channel(server_channel).expect("accept live");
    let _driver_thread = thread::spawn(move || block_on(driver.serve()));
    let (mut writer, _reader) = client_channel.split();
    block_on(write_sync(&mut writer, &hello("/main", 7, 0)));

    let deadline = Instant::now() + TEST_TIMEOUT;
    {
        let mut ready = std::pin::pin!(service.ready());
        while poll_once(ready.as_mut()).is_pending() {
            assert!(
                Instant::now() < deadline,
                "case=ready-stalled-by-parked-route"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
    let pumped = service.pump().expect("pump");
    assert!(pumped.events >= 1, "case=hello-handled got={pumped:?}");
    drop(slow_driver);
}
