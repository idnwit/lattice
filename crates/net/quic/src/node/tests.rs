//! Harness tests of the 12-node.md invariants that hold without `NetCore` (M2.14(b)).

use super::harness::{Harness, key};
use super::{Cmd, ConnKey, Input, NewConn, NewStream, Signal, Value};
use bytes::Bytes;
use lattice_transport::{CloseReason, TransportError};
use std::time::Duration;

/// Longest wait of one step; a hang fails instead of spinning.
pub(super) const LIMIT: Duration = Duration::from_secs(5);

/// Side 0 dials, side 1 accepts.
pub(super) const A: usize = 0;
pub(super) const B: usize = 1;

pub(super) fn conn(v: Option<Value>) -> NewConn {
    match v {
        Some(Value::Conn(Ok(c))) => c,
        other => panic!("want a connection, got {other:?}"),
    }
}

pub(super) fn stream(v: Option<Value>) -> NewStream {
    match v {
        Some(Value::Stream(Ok(s))) => s,
        other => panic!("want a stream, got {other:?}"),
    }
}

/// A dials B and B accepts: both sides' connections.
pub(super) fn connected(h: &mut Harness) -> (NewConn, NewConn) {
    let (peer, addr) = (h.peers[B].id, h.peers[B].addr);
    h.cmd(A, Cmd::AddPeer { peer, addr });
    let accept = h.cmd(B, Cmd::Accept);
    let dial = h.cmd(A, Cmd::Connect { peer });
    let a = conn(h.wait(A, dial, LIMIT));
    let b = conn(h.wait(B, accept, LIMIT));
    (a, b)
}

pub(super) fn write(h: &mut Harness, side: usize, s: NewStream, bytes: &[u8]) -> Option<Value> {
    let bytes = Bytes::copy_from_slice(bytes);
    let id = h.cmd(
        side,
        Cmd::Write {
            conn: s.conn,
            stream: s.id,
            bytes,
        },
    );
    h.wait(side, id, LIMIT)
}

/// Reads until `n` bytes came, or an end or error.
pub(super) fn read(
    h: &mut Harness,
    side: usize,
    s: NewStream,
    n: usize,
) -> Result<Vec<u8>, TransportError> {
    let mut got = Vec::new();
    while got.len() < n {
        let id = h.cmd(
            side,
            Cmd::Read {
                conn: s.conn,
                stream: s.id,
                max: 64 * 1024,
            },
        );
        match h.wait(side, id, LIMIT) {
            Some(Value::Read(Ok(Some(b)))) => got.extend_from_slice(&b),
            Some(Value::Read(Ok(None))) => break,
            Some(Value::Read(Err(e))) => return Err(e),
            other => panic!("want a read, got {other:?}"),
        }
    }
    Ok(got)
}

/// A opens a stream and says `hello`; B accepts it and reads it.
pub(super) fn streams(h: &mut Harness, a: ConnKey, b: ConnKey) -> (NewStream, NewStream) {
    let open = h.cmd(A, Cmd::OpenBi { conn: a });
    let sa = stream(h.wait(A, open, LIMIT));
    assert_eq!(write(h, A, sa, b"hello"), Some(Value::Done(Ok(()))));
    let accept = h.cmd(B, Cmd::AcceptBi { conn: b });
    let sb = stream(h.wait(B, accept, LIMIT));
    assert_eq!(read(h, B, sb, 5), Ok(b"hello".to_vec()));
    (sa, sb)
}

#[test]
fn two_nodes_echo_on_a_bi_stream() {
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    assert_eq!((a.peer, b.peer), (h.peers[B].id, h.peers[A].id));
    let (sa, sb) = streams(&mut h, a.key, b.key);
    assert_eq!(write(&mut h, B, sb, b"world"), Some(Value::Done(Ok(()))));
    assert_eq!(read(&mut h, A, sa, 5), Ok(b"world".to_vec()));
}

#[test]
fn a_send_error_never_ends_the_connection() {
    // 12-node.md, rule 7 and invariant 1; FR1.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.fail_from = Some(A);
    let data = vec![7u8; 20_000];
    assert_eq!(write(&mut h, A, sa, &data), Some(Value::Done(Ok(()))));
    h.run_for(Duration::from_secs(3));
    assert!(h.failed_sends > 0, "the sends failed");
    h.fail_from = None;
    assert_eq!(read(&mut h, B, sb, data.len()), Ok(data));
}

#[test]
fn a_wrong_key_at_the_address_is_an_identity_mismatch() {
    let mut h = Harness::new();
    let (impostor, addr) = (key(3).node_id(), h.peers[B].addr);
    h.cmd(
        A,
        Cmd::AddPeer {
            peer: impostor,
            addr,
        },
    );
    let dial = h.cmd(A, Cmd::Connect { peer: impostor });
    assert_eq!(
        h.wait(A, dial, LIMIT),
        Some(Value::Conn(Err(TransportError::IdentityMismatch)))
    );
}

#[test]
fn an_unknown_peer_is_unreachable() {
    let mut h = Harness::new();
    let dial = h.cmd(
        A,
        Cmd::Connect {
            peer: key(3).node_id(),
        },
    );
    assert_eq!(
        h.take(A, dial),
        Some(Value::Conn(Err(TransportError::Unreachable)))
    );
}

#[test]
fn a_second_connect_reuses_the_connection() {
    // D4.
    let mut h = Harness::new();
    let (a, _) = connected(&mut h);
    let again = h.cmd(A, Cmd::Connect { peer: a.peer });
    let again = conn(h.take(A, again));
    assert_eq!(again.key, a.key);
    assert_eq!(again.origin, super::Origin::Reused);
}

#[test]
fn a_cancelled_dial_closes_its_connection() {
    // 12-node.md, rule 17 and invariant 8.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    h.input(
        A,
        Input::Unclaimed {
            id: super::CallId(0),
            value: Value::Conn(Ok(a)),
        },
    );
    let accept = h.cmd(B, Cmd::AcceptBi { conn: b.key });
    assert_eq!(
        h.wait(B, accept, LIMIT),
        Some(Value::Stream(Err(TransportError::Closed)))
    );
    let dial = h.cmd(A, Cmd::Connect { peer: a.peer });
    let fresh = conn(h.wait(A, dial, LIMIT));
    assert_ne!(fresh.key, a.key, "the closed connection is not reused");
}

#[test]
fn an_unclaimed_reused_connection_stays_open() {
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let again = h.cmd(A, Cmd::Connect { peer: a.peer });
    let again = conn(h.take(A, again));
    h.input(
        A,
        Input::Unclaimed {
            id: super::CallId(0),
            value: Value::Conn(Ok(again)),
        },
    );
    let (sa, _) = streams(&mut h, a.key, b.key);
    assert_eq!(sa.conn, a.key);
}

#[test]
fn an_unclaimed_accept_waits_for_the_next_accept() {
    let mut h = Harness::new();
    let (_, b) = connected(&mut h);
    h.input(
        B,
        Input::Unclaimed {
            id: super::CallId(0),
            value: Value::Conn(Ok(b)),
        },
    );
    let accept = h.cmd(B, Cmd::Accept);
    assert_eq!(conn(h.take(B, accept)).key, b.key);
}

#[test]
fn a_cancelled_open_resets_its_stream() {
    // 12-node.md, rule 17 and invariant 8.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, _) = streams(&mut h, a.key, b.key);
    let open = h.cmd(A, Cmd::OpenBi { conn: a.key });
    let lost = stream(h.take(A, open));
    h.input(
        A,
        Input::Unclaimed {
            id: super::CallId(0),
            value: Value::Stream(Ok(lost)),
        },
    );
    assert_eq!(
        write(&mut h, A, lost, b"x"),
        Some(Value::Done(Err(TransportError::Closed))),
        "the reset stream is gone"
    );
    let accept = h.cmd(B, Cmd::AcceptBi { conn: b.key });
    let seen = stream(h.wait(B, accept, LIMIT));
    assert_eq!(read(&mut h, B, seen, 1), Err(TransportError::Closed));
    assert_eq!(write(&mut h, A, sa, b"still"), Some(Value::Done(Ok(()))));
}

#[test]
fn an_unclaimed_accepted_stream_waits_for_the_next_accept_bi() {
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (_, sb) = streams(&mut h, a.key, b.key);
    h.input(
        B,
        Input::Unclaimed {
            id: super::CallId(0),
            value: Value::Stream(Ok(sb)),
        },
    );
    let accept = h.cmd(B, Cmd::AcceptBi { conn: b.key });
    assert_eq!(stream(h.take(B, accept)).id, sb.id);
}

#[test]
fn a_clone_close_then_drop_closes_once() {
    // 12-node.md, rule 18 and invariant 9: the first close wins over a later drop's value.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, _) = streams(&mut h, a.key, b.key);
    let close = |reason| {
        Input::Signal(Signal::Close {
            conn: b.key,
            reason,
        })
    };
    h.input(B, close(CloseReason::Refused));
    h.input(
        B,
        Input::Signal(Signal::ConnDropped {
            conn: b.key,
            close: Some(CloseReason::Done),
        }),
    );
    assert_eq!(read(&mut h, A, sa, 1), Err(TransportError::Refused));
}

#[test]
fn the_last_handle_drop_drains_like_shutdown() {
    // 12-node.md, rules 20 and 22, invariant 13.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.input(
        B,
        Input::Signal(Signal::SendEnded {
            conn: b.key,
            stream: sb.id,
        }),
    );
    h.input(
        B,
        Input::Signal(Signal::RecvDropped {
            conn: b.key,
            stream: sb.id,
        }),
    );
    h.input(
        B,
        Input::Signal(Signal::ConnDropped {
            conn: b.key,
            close: None,
        }),
    );
    assert!(!h.peers[B].exited, "the transport still holds it (D4)");
    h.input(B, Input::Signal(Signal::TransportDropped));
    h.run_for(super::SHUTDOWN_WAIT);
    assert!(h.peers[B].exited);
    let end = read(&mut h, A, sa, 1);
    assert!(
        matches!(end, Ok(ref b) if b.is_empty()) || end == Err(TransportError::Closed),
        "the finish or the close ended the stream: {end:?}"
    );
    let open = h.cmd(A, Cmd::OpenBi { conn: a.key });
    assert_eq!(
        h.wait(A, open, LIMIT),
        Some(Value::Stream(Err(TransportError::Closed)))
    );
}

#[test]
fn shutdown_replies_and_exits() {
    let mut h = Harness::new();
    let (_, _) = connected(&mut h);
    let id = h.cmd(A, Cmd::Shutdown);
    assert_eq!(h.wait(A, id, LIMIT), Some(Value::Done(Ok(()))));
    assert!(h.peers[A].exited);
}

#[test]
fn a_restarted_node_resets_the_old_connection() {
    // 12-node.md, rule 15 and invariant 6: the stateless reset key is stable per node key.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, _) = streams(&mut h, a.key, b.key);
    h.restart(B);
    assert_eq!(write(&mut h, A, sa, b"anyone?"), Some(Value::Done(Ok(()))));
    let start = h.now;
    assert_eq!(read(&mut h, A, sa, 1), Err(TransportError::Closed));
    assert!(
        h.now - start < Duration::from_secs(2),
        "reset after {:?}, not the idle timeout",
        h.now - start
    );
}

/// One run of a fixed scenario: its trace.
fn scenario() -> Vec<(Duration, usize, String)> {
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    write(&mut h, B, sb, b"back");
    assert_eq!(read(&mut h, A, sa, 4), Ok(b"back".to_vec()));
    h.trace
}

/// Drops byte payloads: TLS draws its own randomness (12-node.md, TBD under rule 24).
fn behavior(trace: Vec<(Duration, usize, String)>) -> Vec<(Duration, usize, String)> {
    trace
        .into_iter()
        .map(|(t, i, s)| (t, i, s.split("Ok(Some(b").next().unwrap_or("").to_owned()))
        .collect()
}

#[test]
fn the_same_inputs_give_the_same_outputs() {
    // 12-node.md, invariant 14: behavior and timing.
    assert_eq!(behavior(scenario()), behavior(scenario()));
}
