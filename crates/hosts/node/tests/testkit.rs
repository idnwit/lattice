#![cfg(feature = "testkit")]
#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test failures are explicit harness failures"
)]

use lattice_link_contract::{Chain, PathKind, PeerAddr, PeerState};
use lattice_node::{NodeConn, NodeHandle, NodeOpError, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use lattice_reliable_contract::CloseReason;
use lattice_rpc::TEST_CHANNEL_ID;
use lattice_rpc::testkit::{EchoReq, EchoResp, StreamMeta, StreamReq};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

/// Hang backstop for one loopback operation. It is not a latency bound: a
/// healthy roundtrip takes milliseconds even in a loaded debug build.
const OP_DEADLINE: Duration = Duration::from_secs(10);

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_ports<const N: usize>() -> [u16; N] {
    let sockets: Vec<UdpSocket> = (0..N)
        .map(|_| UdpSocket::bind(loopback(0)).expect("reserve udp port"))
        .collect();
    let ports: Vec<u16> = sockets
        .iter()
        .map(|socket| socket.local_addr().expect("reserved local addr").port())
        .collect();
    ports.try_into().expect("exact port count")
}

fn options(dir: &Path, bind: u16, relay: u16) -> NodeOptions {
    NodeOptions::new(dir.to_path_buf(), loopback(bind), loopback(relay))
}

fn write_config(dir: &Path, peer: lattice_link_contract::NodeId, peer_port: u16) {
    let mut config = Config::new(Role::Deck, Vec::new(), None).expect("valid deck config");
    let chain = Chain::direct(loopback(peer_port));
    let pin = PeerPin::new(peer, None, vec![PeerAddr::new(peer, chain)]).expect("valid pin");
    config.upsert_peer(pin).expect("pin usable");
    save_config(dir, &config).expect("write config");
}

fn verify_echo_and_stream(conn: &NodeConn) {
    let response: EchoResp = conn
        .unary_call_with_timeout("test.echo", &EchoReq::new(b"ping".to_vec()), OP_DEADLINE)
        .expect("echo rpc");
    assert_eq!(
        response,
        EchoResp::Ok {
            data: b"ping".to_vec()
        },
        "case=echo_exact"
    );
    let mut streamed = conn
        .streamed_call::<_, StreamMeta>("test.stream", &StreamReq::new(2, 3))
        .expect("stream rpc");
    assert_eq!(
        streamed.metadata(),
        &StreamMeta::Meta { total_len: 6 },
        "case=stream_metadata"
    );
    let mut payload = Vec::new();
    let mut buf = [0_u8; 4];
    while let Some(n) = streamed.read_payload(&mut buf).expect("stream payload") {
        payload.extend_from_slice(&buf[..n]);
    }
    assert_eq!(payload, [0, 0, 0, 1, 1, 1], "case=stream_payload");
    let mut empty_stream = conn
        .streamed_call_with_timeout::<_, StreamMeta>(
            "test.stream",
            &StreamReq::new(0, 1),
            OP_DEADLINE,
        )
        .expect("empty stream rpc");
    let mut one = [0_u8; 1];
    assert_eq!(
        empty_stream
            .read_payload_with_timeout(&mut one, OP_DEADLINE)
            .expect("empty stream eof"),
        None,
        "case=empty_stream_eof"
    );
    let unknown = conn.unary_call::<_, EchoResp>("test.unknown", &EchoReq::new(Vec::new()));
    assert!(unknown.is_err(), "case=unknown_method_reset");
}

fn verify_channel_echo(conn: &NodeConn) {
    let mut channel = conn
        .open_channel_with_timeout(TEST_CHANNEL_ID, OP_DEADLINE)
        .expect("open test channel");
    assert_eq!(channel.channel_id(), TEST_CHANNEL_ID, "case=channel_id");
    channel
        .write_postcard(&"probe/0".to_owned())
        .expect("write postcard probe");
    channel.write_message(b"probe/1").expect("write raw probe");
    channel.finish().expect("finish opener direction");
    assert_eq!(
        channel
            .read_postcard_with_timeout::<String>(OP_DEADLINE)
            .expect("read postcard echo"),
        Some("probe/0".to_owned()),
        "case=postcard_echo"
    );
    assert_eq!(
        channel.read_message().expect("read raw echo").as_deref(),
        Some(b"probe/1".as_slice()),
        "case=raw_echo"
    );
    assert!(
        channel.read_message().expect("accept finish").is_none(),
        "case=accept_finishes_after_echoes"
    );
    let mut reset_channel = conn
        .open_channel(TEST_CHANNEL_ID)
        .expect("open reset channel");
    reset_channel
        .write_message(b"reset-probe")
        .expect("write reset probe");
    assert_eq!(
        reset_channel
            .read_message()
            .expect("read reset probe echo")
            .as_deref(),
        Some(b"reset-probe".as_slice()),
        "case=reset_probe_echo"
    );
    reset_channel.reset().expect("caller reset is independent");
}

/// Ten sequential unary calls and ten sequential channel echoes on one
/// connection each answer in order with their own payload.
///
/// Prompt owner wakeup on command submission is proven deterministically by
/// `lattice-reliable-quic`'s `an_accepted_command_wakes_the_owner_activity_sleep`.
/// This loopback test is not a latency check: each roundtrip only has the
/// generous `OP_DEADLINE`, a hang backstop that a loaded debug build never hits.
fn verify_sequential_framed_throughput(conn: &NodeConn) {
    for index in 0..10_u8 {
        let response: EchoResp = conn
            .unary_call_with_timeout("test.echo", &EchoReq::new(vec![index]), OP_DEADLINE)
            .expect("sequential echo rpc");
        assert_eq!(
            response,
            EchoResp::Ok { data: vec![index] },
            "case=sequential_echo_{index}"
        );
    }

    let mut channel = conn
        .open_channel_with_timeout(TEST_CHANNEL_ID, OP_DEADLINE)
        .expect("open throughput channel");
    for index in 0..10_u8 {
        channel
            .write_postcard_with_timeout(&index, OP_DEADLINE)
            .expect("write throughput frame");
        assert_eq!(
            channel
                .read_postcard_with_timeout::<u8>(OP_DEADLINE)
                .expect("read throughput echo"),
            Some(index),
            "case=sequential_channel_echo_{index}"
        );
    }
    // A deadline drops only the local wait; the pending read may consume later
    // bytes, so this probe pattern intentionally does not reuse the channel.
    assert!(
        matches!(
            channel.read_message_with_timeout(Duration::from_millis(5)),
            Err(NodeOpError::Deadline)
        ),
        "case=channel_read_deadline"
    );
}

fn wait_for_direct_up(node: &NodeHandle, peer: lattice_link_contract::NodeId) {
    let started = Instant::now();
    while started.elapsed() < OP_DEADLINE {
        if let Some(status) = node.peer_status(peer)
            && status.state == Some(PeerState::Up)
            && status.path == Some(PathKind::Direct)
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("peer status did not become up/direct");
}

#[test]
fn testkit_echo_method_and_channel_echo_finish_semantics_work_end_to_end() {
    let dir_a = tempfile::tempdir().expect("tempdir a");
    let dir_b = tempfile::tempdir().expect("tempdir b");
    let key_a = load_or_create_identity(dir_a.path()).expect("identity a");
    let key_b = load_or_create_identity(dir_b.path()).expect("identity b");
    let id_a = key_a.node_id();
    let id_b = key_b.node_id();
    let [port_a, port_b, relay] = free_ports();
    write_config(dir_a.path(), id_b, port_b);
    write_config(dir_b.path(), id_a, port_a);

    let mut a = NodeRuntime::start(&options(dir_a.path(), port_a, relay)).expect("start a");
    let mut b = NodeRuntime::start(&options(dir_b.path(), port_b, relay)).expect("start b");
    b.serve_testkit().expect("b serves the testkit");
    assert!(
        matches!(b.incoming(), Err(NodeOpError::Taken)),
        "case=testkit_and_production_serving_exclusive"
    );
    let conn = a.connect(id_b).expect("connect b");
    assert_eq!(conn.remote_id(), id_b, "case=connect_remote");
    wait_for_direct_up(&a, id_b);
    verify_echo_and_stream(&conn);
    verify_channel_echo(&conn);
    verify_sequential_framed_throughput(&conn);
    conn.close(CloseReason::Done);

    a.shutdown().expect("shutdown a");
    b.shutdown().expect("shutdown b");
}
