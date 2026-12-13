//! Owner and replica engines owned by the caller, bound over in-memory
//! reliable connections.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lattice_link_contract::NodeId;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, RpcConn, SYNC_CHANNEL_ID};
use lattice_sync_channel::{
    OWNER_COMMAND_QUEUE_LEN, OwnerChannel, OwnerRouter, REPLICA_COMMAND_QUEUE_LEN,
    REPLICA_FRAME_QUEUE_LEN, ServeEnd, SyncChannelError, open_replica_channel,
};
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_replica::{Phase, RESYNC_MAX_ATTEMPTS, Replica, ReplicaConfig};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Registry};
use lattice_sync_wire::{SyncMessage, decode_message, encode_message};

const STREAM: &str = "/main";
const TEST_TIMEOUT: Duration = Duration::from_secs(2);

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn rpc_pair() -> (RpcConn<MemoryConn>, RpcConn<MemoryConn>) {
    let (owner_end, replica_end) =
        conn_pair(NodeId::from_bytes([1; 32]), NodeId::from_bytes([2; 32])).expect("conn pair");
    (RpcConn::new(owner_end), RpcConn::new(replica_end))
}

fn owner() -> Owner {
    let mut owner = Owner::new();
    owner
        .register_stream(StreamSpec::memory(
            STREAM,
            7,
            1,
            Node::Map(Default::default()),
            Registry::new(),
        ))
        .expect("valid stream spec");
    owner
}

fn replica() -> Replica {
    Replica::new(ReplicaConfig {
        stream: STREAM.to_owned(),
        schema_version: 1,
        registry: Registry::new(),
    })
    .expect("valid replica")
}

fn set_value(text: &str) -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set("value", Node::string(text)),
    )])
}

type MemoryOwnerChannel = OwnerChannel<MemorySendStream, MemoryRecvStream>;

fn accept_owner_channel(
    rpc: &RpcConn<MemoryConn>,
    router: &mut OwnerRouter,
    owner: &mut Owner,
) -> JoinHandle<Result<(), SyncChannelError>> {
    let Incoming::Channel(channel) = block_on(rpc.accept()).expect("accept") else {
        panic!("case=expected-channel");
    };
    let driver: MemoryOwnerChannel = router.accept_channel(owner, channel).expect("sync channel");
    thread::spawn(move || block_on(driver.serve()))
}

fn pump_until(mut step: impl FnMut() -> bool, case: &str) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while !step() {
        assert!(Instant::now() < deadline, "timed out: case={case}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Raw replica side: sends `hello`, reports the snapshot, returns the delta.
fn spawn_raw_subscriber(
    rpc: RpcConn<MemoryConn>,
    snapshot_seen: std::sync::mpsc::SyncSender<()>,
) -> JoinHandle<SyncMessage> {
    thread::spawn(move || {
        block_on(async {
            let channel = rpc.open_channel(SYNC_CHANNEL_ID).await.expect("open");
            let (mut writer, mut reader) = channel.split();
            let hello = SyncMessage::Hello {
                stream: STREAM.to_owned(),
                incarnation: 0,
                schema_version: 1,
                last_seq: 0,
            };
            writer
                .write_message(&encode_message(&hello))
                .await
                .expect("hello");
            let mut next = async || {
                let frame = reader.read_message().await.expect("read").expect("frame");
                decode_message(&frame).expect("canonical frame")
            };
            assert!(
                matches!(next().await, SyncMessage::Snapshot { seq: 0, .. }),
                "case=snapshot"
            );
            snapshot_seen.send(()).expect("snapshot signal");
            next().await
        })
    })
}

#[test]
fn owner_router_pumps_deltas_to_two_channels_of_an_external_owner() {
    let mut owner = owner();
    let mut router = OwnerRouter::new();
    let (seen_tx, seen_rx) = sync_channel(2);
    let mut subscribers = Vec::new();
    let mut drivers = Vec::new();
    for _ in 0..2 {
        let (owner_rpc, replica_rpc) = rpc_pair();
        subscribers.push(spawn_raw_subscriber(replica_rpc, seen_tx.clone()));
        drivers.push(accept_owner_channel(&owner_rpc, &mut router, &mut owner));
    }
    assert_eq!(router.channel_count(), 2, "case=routes");
    let mut snapshots = 0;
    pump_until(
        || {
            router.pump(&mut owner).expect("pump");
            while seen_rx.try_recv().is_ok() {
                snapshots += 1;
            }
            snapshots == 2
        },
        "both-snapshots",
    );
    owner.apply(STREAM, &set_value("one")).expect("apply");
    let pumped = router.pump(&mut owner).expect("pump delta");
    assert_eq!(pumped.outputs, 2, "case=one-delta-per-channel");
    for subscriber in subscribers {
        let delta = subscriber.join().expect("subscriber");
        assert!(
            matches!(delta, SyncMessage::Delta { seq: 1, .. }),
            "case=delta got={delta:?}"
        );
    }
    assert_eq!(owner.tip(STREAM), Some(1), "case=external-owner-tip");
    drop(router);
    for driver in drivers {
        // The subscriber dropped its stream unfinished and the router is gone:
        // either ends the driver with an error, never with a hang.
        assert!(driver.join().expect("driver").is_err(), "case=driver-end");
    }
}

#[test]
fn replica_link_delivers_snapshot_and_delta_to_an_external_replica() {
    let mut owner = owner();
    let mut router = OwnerRouter::new();
    let mut replica = replica();
    let (owner_rpc, replica_rpc) = rpc_pair();
    let (driver, mut link) = block_on(open_replica_channel(&replica_rpc)).expect("open");
    let replica_driver = thread::spawn(move || block_on(driver.serve()));
    let owner_driver = accept_owner_channel(&owner_rpc, &mut router, &mut owner);
    pump_until(
        || {
            router.pump(&mut owner).expect("owner pump");
            link.pump(&mut replica);
            replica.phase() == Phase::Live
        },
        "snapshot",
    );
    assert_eq!(replica.incarnation(), 7, "case=snapshot-incarnation");
    owner.apply(STREAM, &set_value("one")).expect("apply");
    pump_until(
        || {
            router.pump(&mut owner).expect("owner pump");
            link.pump_with(&mut replica, Replica::handle, Replica::poll_output);
            replica.watermark() == 1
        },
        "delta",
    );
    assert_eq!(replica.state(), owner.state(STREAM), "case=converged");
    drop(router);
    pump_until(
        || {
            link.pump(&mut replica);
            link.is_closed()
        },
        "close",
    );
    assert_eq!(replica.phase(), Phase::Idle, "case=closed-phase");
    assert_eq!(replica.watermark(), 1, "case=resume-point-kept");
    assert!(
        matches!(
            replica_driver.join().expect("driver"),
            Ok(ServeEnd::PeerFinished)
        ),
        "case=replica-end"
    );
    assert!(
        owner_driver.join().expect("owner driver").is_err(),
        "case=owner-end"
    );
}

#[test]
fn replica_queue_bounds_are_stable() {
    assert_eq!(
        REPLICA_COMMAND_QUEUE_LEN,
        RESYNC_MAX_ATTEMPTS as usize + 2,
        "case=command-bound"
    );
    assert_eq!(
        REPLICA_FRAME_QUEUE_LEN, OWNER_COMMAND_QUEUE_LEN,
        "case=frame-bound"
    );
}

/// Raw owner side: answers `hello` with `frames`, then ends its send side
/// cleanly (`finish`) or abruptly (drop), and returns what it reads next.
fn spawn_raw_owner(
    rpc: RpcConn<MemoryConn>,
    frames: Vec<Vec<u8>>,
    finish: bool,
) -> JoinHandle<Result<Option<SyncMessage>, lattice_rpc::RpcError>> {
    thread::spawn(move || {
        block_on(async {
            let Incoming::Channel(channel) = rpc.accept().await.expect("accept") else {
                panic!("case=expected-channel");
            };
            let (mut writer, mut reader) = channel.split();
            let hello = reader.read_message().await.expect("read").expect("hello");
            assert!(
                matches!(decode_message(&hello), Ok(SyncMessage::Hello { .. })),
                "case=hello"
            );
            for frame in frames {
                writer.write_message(&frame).await.expect("write frame");
            }
            if finish {
                writer.finish().expect("finish");
            } else {
                drop(writer);
            }
            let next = reader.read_message().await?;
            Ok(next.map(|frame| decode_message(&frame).expect("canonical frame")))
        })
    })
}

#[test]
fn bad_frame_then_peer_finish_ends_in_reset() {
    let (owner_rpc, replica_rpc) = rpc_pair();
    let owner_side = spawn_raw_owner(owner_rpc, vec![vec![0xff]], true);
    let mut replica = replica();
    let end = block_on(lattice_sync_channel::serve_replica(
        &replica_rpc,
        &mut replica,
    ));
    assert!(
        matches!(end, Ok(ServeEnd::Reset)),
        "case=serve-end got={end:?}"
    );
    let next = owner_side.join().expect("owner side");
    assert!(next.is_err(), "case=stream-reset got={next:?}");
}

#[test]
fn resync_is_written_before_a_read_error_ends_the_channel() {
    let (owner_rpc, replica_rpc) = rpc_pair();
    let gap = encode_message(&SyncMessage::Delta {
        seq: 1,
        ops: vec![0],
    });
    let owner_side = spawn_raw_owner(owner_rpc, vec![gap], false);
    let mut replica = replica();
    let end = block_on(lattice_sync_channel::serve_replica(
        &replica_rpc,
        &mut replica,
    ));
    assert!(end.is_err(), "case=read-error got={end:?}");
    let next = owner_side.join().expect("owner side");
    assert!(
        matches!(next, Ok(Some(SyncMessage::Resync))),
        "case=resync-first got={next:?}"
    );
    assert_eq!(replica.phase(), Phase::Idle, "case=closed");
}

#[test]
fn external_link_waits_on_ready_and_resets_after_a_bad_frame_then_finish() {
    let (owner_rpc, replica_rpc) = rpc_pair();
    let owner_side = spawn_raw_owner(owner_rpc, vec![vec![0xff]], true);
    let mut replica = replica();
    let (driver, mut link) = block_on(open_replica_channel(&replica_rpc)).expect("open");
    let replica_driver = thread::spawn(move || block_on(driver.serve()));
    block_on(async {
        loop {
            link.pump(&mut replica);
            if link.is_closed() {
                break;
            }
            link.ready().await;
        }
    });
    let end = replica_driver.join().expect("driver");
    assert!(
        matches!(end, Ok(ServeEnd::Reset)),
        "case=serve-end got={end:?}"
    );
    assert!(
        owner_side.join().expect("owner side").is_err(),
        "case=stream-reset"
    );
    assert_eq!(replica.phase(), Phase::Idle, "case=closed");
}

#[test]
fn router_and_service_ready_resolve_on_an_inbound_hello() {
    let mut owner = owner();
    let mut router = OwnerRouter::new();
    let (owner_rpc, replica_rpc) = rpc_pair();
    let (seen_tx, _seen_rx) = sync_channel(1);
    let _subscriber = spawn_raw_subscriber(replica_rpc, seen_tx);
    let _driver = accept_owner_channel(&owner_rpc, &mut router, &mut owner);
    block_on(router.ready());
    let pumped = router.pump(&mut owner).expect("pump");
    assert!(pumped.events >= 1, "case=router-hello got={pumped:?}");

    let mut service = lattice_sync_channel::OwnerService::new(self::owner());
    let (owner_rpc, replica_rpc) = rpc_pair();
    let (seen_tx, _seen_rx) = sync_channel(1);
    let _subscriber = spawn_raw_subscriber(replica_rpc, seen_tx);
    let Incoming::Channel(channel) = block_on(owner_rpc.accept()).expect("accept") else {
        panic!("case=expected-channel");
    };
    let driver = service.accept_channel(channel).expect("sync channel");
    let _driver = thread::spawn(move || block_on(driver.serve()));
    block_on(service.ready());
    let pumped = service.pump().expect("pump");
    assert!(pumped.events >= 1, "case=service-hello got={pumped:?}");
}
