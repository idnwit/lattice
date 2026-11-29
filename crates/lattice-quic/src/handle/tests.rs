//! Handle rules with the test as the owner: no socket, no `Node` (12-node.md, rules 17–19).

use super::*;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_transport::PathKind;
use quinn_proto::{Dir, Side, StreamId};
use std::time::Duration;

/// Long enough for a request to reach the channel; the read is then cancelled.
const CANCEL_AFTER: Duration = Duration::from_millis(20);

fn sid() -> StreamId {
    StreamId::new(Side::Client, Dir::Bi, 0)
}

fn recv(capacity: usize) -> (NodeRecv, mpsc::Receiver<Call>, oneshot::Receiver<()>) {
    let (tx, rx) = mpsc::channel(capacity);
    let (dropped, dropped_rx) = oneshot::channel();
    (
        NodeRecv::new(ConnKey(1), sid(), tx, dropped),
        rx,
        dropped_rx,
    )
}

/// Reads with a timeout that cancels it.
async fn cancelled_read(r: &mut NodeRecv) {
    let mut buf = [0u8; 64];
    let got = tokio::time::timeout(CANCEL_AFTER, r.read(&mut buf)).await;
    assert!(got.is_err(), "the read had nothing to return: {got:?}");
}

fn reply(call: Call, value: Reply) {
    call.reply
        .expect("a read waits for its reply")
        .send(value)
        .expect("the handle keeps the receiver");
}

#[tokio::test]
async fn a_cancelled_read_keeps_its_bytes() {
    // 12-node.md, rule 17 and invariant 7.
    let (mut r, mut owner, _dropped) = recv(4);
    cancelled_read(&mut r).await;
    let call = owner.try_recv().expect("one read request");
    reply(
        call,
        Reply::Read(Ok(Some(Bytes::from_static(b"hello world")))),
    );
    let mut got = Vec::new();
    let mut buf = [0u8; 4];
    while got.len() < 11 {
        let n = r.read(&mut buf).await.unwrap().unwrap();
        got.extend_from_slice(&buf[..n]);
    }
    assert_eq!(got, b"hello world");
    assert!(
        owner.try_recv().is_err(),
        "the leftover bytes needed no new request"
    );
}

#[tokio::test]
async fn repeated_cancelled_reads_leave_one_request() {
    // 12-node.md, rule 17 and invariant 7.
    let (mut r, mut owner, _dropped) = recv(4);
    for _ in 0..5 {
        cancelled_read(&mut r).await;
    }
    let call = owner.try_recv().expect("one read request");
    assert!(
        owner.try_recv().is_err(),
        "only one request reached the owner"
    );
    reply(call, Reply::Read(Ok(None)));
    let mut buf = [0u8; 4];
    assert_eq!(r.read(&mut buf).await, Ok(None));
}

/// A connection handle and the owner's ends: commands, close latch, drop signal.
type ConnUnderTest = (
    NodeConn,
    mpsc::Receiver<Call>,
    watch::Receiver<Option<CloseReason>>,
    oneshot::Receiver<Option<CloseReason>>,
);

/// A connection handle on a command channel of `capacity`, and the owner's ends.
fn conn(capacity: usize) -> ConnUnderTest {
    let (cmd, owner) = mpsc::channel(capacity);
    let (close, close_rx) = watch::channel(None);
    let (_, path) = watch::channel(PathInfo::new(PathKind::Direct, Duration::ZERO));
    let (dropped, dropped_rx) = oneshot::channel();
    let parts = ConnParts {
        key: ConnKey(1),
        peer: NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id(),
        cmd,
        close: Arc::new(close),
        path,
        datagram_max: 1000,
        dropped,
    };
    (NodeConn::new(parts), owner, close_rx, dropped_rx)
}

#[tokio::test]
async fn close_survives_a_full_command_channel() {
    // 12-node.md, rule 18 and invariant 9.
    let (c, _owner, mut close, dropped) = conn(1);
    c.send_datagram(Bytes::from_static(b"fills")).unwrap();
    assert_eq!(
        c.send_datagram(Bytes::from_static(b"lost")),
        Ok(()),
        "a full channel is loss"
    );
    c.close(CloseReason::Refused);
    assert!(close.has_changed().unwrap());
    assert_eq!(*close.borrow_and_update(), Some(CloseReason::Refused));
    drop(c);
    assert_eq!(dropped.await, Ok(Some(CloseReason::Refused)));
}

#[tokio::test]
async fn a_clone_close_then_drop_closes_once() {
    // 12-node.md, rule 18 and invariant 9.
    let (a, _owner, mut close, mut dropped) = conn(4);
    let b = a.clone();
    b.close(CloseReason::Refused);
    assert!(close.has_changed().unwrap());
    assert_eq!(*close.borrow_and_update(), Some(CloseReason::Refused));
    a.close(CloseReason::Done);
    assert!(!close.has_changed().unwrap(), "the first close wins");
    drop(b);
    assert!(dropped.try_recv().is_err(), "a clone is still live");
    drop(a);
    assert_eq!(dropped.await, Ok(Some(CloseReason::Refused)));
}

#[tokio::test]
async fn many_network_changes_reach_the_node_as_one() {
    // 12-node.md, rule 19 and invariant 12.
    let (cmd, _owner) = mpsc::channel(1);
    let (network, mut seen) = watch::channel(0u64);
    let (dropped, _dropped_rx) = oneshot::channel();
    let id = NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id();
    let (_all, all) = watch::channel(Vec::new());
    let relays = crate::handle::RelayWatches { all, home: None };
    let t = NodeTransport::new(
        cmd,
        id,
        "127.0.0.1:1".parse().unwrap(),
        network,
        relays,
        dropped,
    );
    for _ in 0..100 {
        t.network_changed();
    }
    seen.changed().await.unwrap();
    seen.borrow_and_update();
    assert!(!seen.has_changed().unwrap(), "one input for all of them");
}
