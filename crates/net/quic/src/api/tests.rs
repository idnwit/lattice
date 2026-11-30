//! Handle rules with the test as the owner: no socket, no `Node` (12-node.md, rules 12,
//! 17–19).

use super::*;
use crate::msg::{ConnKey, ReadItem, Shown};
use crate::owner::{ConnParts, StreamParts};
use bytes::Bytes;
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_transport::{CloseReason, Conn, LinkStatus, PathInfo, PathKind, RecvStream};
use quinn_proto::{Dir, Side, StreamId};
use std::sync::Arc;
use tokio::sync::mpsc;

/// Long enough for a read to start waiting; it is then cancelled.
const CANCEL_AFTER: Duration = Duration::from_millis(20);

/// A receive half and the owner's end of its read channel.
fn recv() -> (QuicRecv, mpsc::Sender<ReadItem>) {
    let (cmd, _owner) = mpsc::channel(1);
    let (reads_tx, reads) = mpsc::channel(crate::msg::READ_CHUNKS);
    let parts = StreamParts {
        conn: ConnKey(1),
        id: StreamId::new(Side::Client, Dir::Bi, 0),
        cmd,
        ended: oneshot::channel().0,
        reads,
    };
    (stream::streams(parts).1, reads_tx)
}

/// Reads with a timeout that cancels it.
async fn cancelled_read(r: &mut QuicRecv) {
    let mut buf = [0u8; 64];
    let got = tokio::time::timeout(CANCEL_AFTER, r.read(&mut buf)).await;
    assert!(got.is_err(), "the read had nothing to return: {got:?}");
}

#[tokio::test]
async fn a_cancelled_read_keeps_its_bytes() {
    // 12-node.md, rule 17 and invariant 7.
    let (mut r, owner) = recv();
    for _ in 0..3 {
        cancelled_read(&mut r).await;
    }
    owner
        .try_send(Ok(Some(Bytes::from_static(b"hello "))))
        .unwrap();
    owner
        .try_send(Ok(Some(Bytes::from_static(b"world"))))
        .unwrap();
    owner.try_send(Ok(None)).unwrap();
    let mut got = Vec::new();
    let mut buf = [0u8; 4];
    while let Some(n) = r.read(&mut buf).await.unwrap() {
        got.extend_from_slice(&buf[..n]);
    }
    assert_eq!(got, b"hello world");
    assert_eq!(r.read(&mut buf).await, Ok(None), "the end is kept");
}

#[tokio::test]
async fn a_read_returns_the_stream_error_then_keeps_it() {
    // 12-node.md, rule 17: an error ends the stream; a gone owner is `transport.closed`.
    let (mut r, owner) = recv();
    owner.try_send(Err(TransportError::Refused)).unwrap();
    drop(owner);
    let mut buf = [0u8; 4];
    for _ in 0..2 {
        assert_eq!(r.read(&mut buf).await, Err(TransportError::Refused));
    }
    let (mut gone, _) = recv();
    assert_eq!(gone.read(&mut buf).await, Err(TransportError::Closed));
}

/// A connection handle and the owner's ends: commands, close latch, drop signal.
type ConnUnderTest = (
    QuicConn,
    mpsc::Receiver<Call>,
    watch::Receiver<Option<CloseReason>>,
    oneshot::Receiver<Option<CloseReason>>,
);

/// A connection handle on a command channel of `capacity`, and the owner's ends.
fn conn(capacity: usize) -> ConnUnderTest {
    let (c, owner, close_rx, dropped_rx, _status) = conn_with_status(capacity);
    (c, owner, close_rx, dropped_rx)
}

/// A healthy relay link at `rtt_ms`.
fn link(rtt_ms: u64) -> LinkStatus {
    LinkStatus::new(
        PathInfo::new(PathKind::Relay, Duration::from_millis(rtt_ms)),
        true,
    )
}

/// [`ConnUnderTest`] plus the owner's status sender (rule 12).
type ConnWithStatus = (
    QuicConn,
    mpsc::Receiver<Call>,
    watch::Receiver<Option<CloseReason>>,
    oneshot::Receiver<Option<CloseReason>>,
    watch::Sender<Shown>,
);

/// [`conn`], plus the owner's status sender, starting at `link(10)`.
fn conn_with_status(capacity: usize) -> ConnWithStatus {
    let (cmd, owner) = mpsc::channel(capacity);
    let (close, close_rx) = watch::channel(None);
    let (status_tx, status) = watch::channel(Shown {
        link: link(10),
        ended: None,
    });
    let (dropped, dropped_rx) = oneshot::channel();
    let parts = ConnParts {
        key: ConnKey(1),
        peer: NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id(),
        cmd,
        close: Arc::new(close),
        status,
        datagram_max: 1000,
        dropped,
    };
    (QuicConn::new(parts), owner, close_rx, dropped_rx, status_tx)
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
    let t = QuicTransport::new(TransportParts {
        cmd,
        local_id: id,
        local_addr: "127.0.0.1:1".parse().unwrap(),
        network,
        relays: RelayWatches { all, home: None },
        dropped,
    });
    for _ in 0..100 {
        t.network_changed();
    }
    seen.changed().await.unwrap();
    seen.borrow_and_update();
    assert!(!seen.has_changed().unwrap(), "one input for all of them");
}

/// Waits for the next status, or fails the test after `CANCEL_AFTER`.
async fn next_status(c: &mut QuicConn) -> Result<LinkStatus, TransportError> {
    tokio::time::timeout(CANCEL_AFTER, c.status_changed())
        .await
        .expect("a status without waiting")
}

#[tokio::test]
async fn status_changed_starts_with_the_current_value() {
    // 12-node.md, rule 12 and invariant 17; 01-transport.md, Transport trait rule 5.
    let (mut c, _owner, _close, _dropped, status) = conn_with_status(4);
    assert_eq!(next_status(&mut c).await, Ok(link(10)), "the current value");
    let waiting = tokio::time::timeout(CANCEL_AFTER, c.status_changed()).await;
    assert!(waiting.is_err(), "no new value yet: {waiting:?}");
    let mut clone = c.clone();
    assert_eq!(
        next_status(&mut clone).await,
        Ok(link(10)),
        "a clone starts too"
    );
    let stalled = LinkStatus::new(link(30).path(), false);
    status.send_replace(Shown {
        link: stalled,
        ended: None,
    });
    assert_eq!(next_status(&mut c).await, Ok(stalled));
    assert_eq!(c.path(), stalled.path());
}

#[tokio::test]
async fn status_changed_reports_the_end() {
    // 12-node.md, rule 12 and invariant 17: the end on that call and every later one.
    let (mut c, _owner, _close, _dropped, status) = conn_with_status(4);
    assert_eq!(next_status(&mut c).await, Ok(link(10)));
    status.send_replace(Shown {
        link: link(10),
        ended: Some(TransportError::Refused),
    });
    for _ in 0..2 {
        assert_eq!(next_status(&mut c).await, Err(TransportError::Refused));
    }
    let (mut gone, _owner, _close, _dropped, status) = conn_with_status(4);
    next_status(&mut gone).await.ok();
    drop(status);
    assert_eq!(
        next_status(&mut gone).await,
        Err(TransportError::Closed),
        "owner gone"
    );
}

#[tokio::test]
async fn a_cancelled_status_changed_loses_no_value() {
    // 12-node.md, rule 12: a value sent after a cancelled call reaches the next call.
    let (mut c, _owner, _close, _dropped, status) = conn_with_status(4);
    assert_eq!(next_status(&mut c).await, Ok(link(10)));
    let cancelled = tokio::time::timeout(CANCEL_AFTER, c.status_changed()).await;
    assert!(cancelled.is_err(), "nothing new yet: {cancelled:?}");
    status.send_replace(Shown {
        link: link(40),
        ended: None,
    });
    assert_eq!(next_status(&mut c).await, Ok(link(40)));
}
