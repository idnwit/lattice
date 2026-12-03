//! Harness tests of connection and stream lifetimes: drops, reuse, held transmits
//! (12-node.md, rules 5, 17, 18).

use super::harness::Harness;
use super::tests::{A, B, LIMIT, conn, connected, read, read_within, streams, write};
use super::{Cmd, Input, Signal};
use crate::msg::{NewConn, NewStream, SendEnd, Value};
use lattice_transport::TransportError;
use std::time::Duration;

/// Side A's send half of `s` ends with `end`.
fn end_send(h: &mut Harness, s: NewStream, end: SendEnd) {
    let (conn, stream) = (s.conn, s.id);
    h.input(A, Input::Signal(Signal::SendEnded { conn, stream, end }));
}

#[test]
fn only_finish_ends_a_stream_cleanly() {
    // 12-node.md, rule 18: `finish` ends it after the queued bytes; a send half dropped
    // without it resets the stream, so the peer never takes a cut stream for a whole one.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    assert_eq!(write(&mut h, A, sa, b"done"), Some(Value::Done(Ok(()))));
    end_send(&mut h, sa, SendEnd::Finish);
    assert_eq!(
        read(&mut h, B, sb, 64),
        Ok(b"done".to_vec()),
        "then the end"
    );
    let (sa, sb) = streams(&mut h, a.key, b.key);
    end_send(&mut h, sa, SendEnd::Reset);
    assert_eq!(read(&mut h, B, sb, 64), Err(TransportError::Closed));
}

/// A and B dial each other at once: each side's dialed and inbound connections. Each
/// reuse table keeps its dialed one (D4).
pub(super) fn crossed(h: &mut Harness) -> [NewConn; 4] {
    h.reach(A, B).expect("reached");
    // B's session confirms with A's first `DATA`, a ping at its next tick
    // (16-link-handshake.md, rule 20).
    h.run_for(Duration::from_millis(1_500));
    let (to_b, to_a) = (h.peers[B].id, h.peers[A].id);
    let (in_a, in_b) = (h.cmd(A, Cmd::Accept), h.cmd(B, Cmd::Accept));
    let dial_a = h.cmd(A, Cmd::Connect { peer: to_b });
    let dial_b = h.cmd(B, Cmd::Connect { peer: to_a });
    [
        conn(h.wait(A, dial_a, LIMIT)),
        conn(h.wait(A, in_a, LIMIT)),
        conn(h.wait(B, dial_b, LIMIT)),
        conn(h.wait(B, in_b, LIMIT)),
    ]
}

#[test]
fn a_dropped_connection_outside_the_reuse_table_closes() {
    // 12-node.md, rule 18: only the reuse table keeps a connection without handles.
    let mut h = Harness::new();
    let [_, inbound, dialed, _] = crossed(&mut h);
    h.input(
        A,
        Input::Signal(Signal::ConnDropped {
            conn: inbound.key,
            close: None,
        }),
    );
    let accept_bi = h.cmd(B, Cmd::AcceptBi { conn: dialed.key });
    assert_eq!(
        h.wait(B, accept_bi, LIMIT),
        Some(Value::Stream(Err(TransportError::Closed)))
    );
}

#[test]
fn a_dropped_connection_in_the_reuse_table_stays_open() {
    // D4.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    h.input(
        A,
        Input::Signal(Signal::ConnDropped {
            conn: a.key,
            close: None,
        }),
    );
    h.run_for(std::time::Duration::from_secs(1));
    let again = h.cmd(A, Cmd::Connect { peer: a.peer });
    assert_eq!(conn(h.take(A, again)).key, a.key);
    streams(&mut h, a.key, b.key);
}

#[test]
fn an_inbound_connection_keeps_a_live_dialed_entry() {
    // D4: the reuse table keeps the live connection it holds.
    let mut h = Harness::new();
    let [dialed, inbound, _, _] = crossed(&mut h);
    assert_ne!(inbound.key, dialed.key);
    let again = h.cmd(A, Cmd::Connect { peer: dialed.peer });
    assert_eq!(conn(h.take(A, again)).key, dialed.key);
}

#[test]
fn a_held_transmit_goes_out_when_writable() {
    // 12-node.md, rule 5 and invariant 10.
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    let before = h.sent_from(A);
    h.would_block = Some(A);
    let data = vec![9u8; 30_000];
    let id = h.cmd(
        A,
        Cmd::Write {
            conn: sa.conn,
            stream: sa.id,
            bytes: bytes::Bytes::from(data.clone()),
        },
    );
    h.run_for(std::time::Duration::from_millis(500));
    let held = h.held(A).expect("one datagram is held");
    assert_eq!(h.sent_from(A), before, "nothing went out while blocked");
    h.would_block = None;
    assert!(
        h.writable(A) == Some(held),
        "the held datagram goes out first"
    );
    assert_eq!(h.wait(A, id, LIMIT), Some(Value::Done(Ok(()))));
    assert_eq!(read(&mut h, B, sb, data.len()), Ok(data));
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config {
        cases: 16,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x5e_0d_e7_70),
        ..proptest::test_runner::Config::default()
    })]

    /// 12-node.md, invariant 1 (rule 7): send errors of either side, in any pattern, never
    /// end a connection or fail a request; the bytes arrive once sends work again.
    #[test]
    fn a_send_error_never_yields_a_quinn_error(
        spells in proptest::collection::vec((0usize..3, 1u64..3000), 1..8),
    ) {
        let mut h = Harness::new();
        let (a, b) = connected(&mut h);
        let (sa, sb) = streams(&mut h, a.key, b.key);
        let mut sent = Vec::new();
        for (n, (side, ms)) in spells.into_iter().enumerate() {
            h.fail_from = (side < 2).then_some(side);
            let chunk = vec![u8::try_from(n % 250).unwrap_or(0); 3000];
            proptest::prop_assert_eq!(write(&mut h, A, sa, &chunk), Some(Value::Done(Ok(()))));
            sent.extend_from_slice(&chunk);
            h.run_for(Duration::from_millis(ms));
        }
        h.fail_from = None;
        // Below the idle timeout (21 s of errors at most), the backed-off PTO retransmits.
        let got = read_within(&mut h, B, sb, sent.len(), Duration::from_secs(60));
        proptest::prop_assert_eq!(got, Ok(sent));
        for (i, key) in [(A, a.key), (B, b.key)] {
            let c = h.peers[i].node.conns.get(&key).expect("live");
            proptest::prop_assert_eq!(&c.lost, &None, "side {}", i);
        }
    }
}
