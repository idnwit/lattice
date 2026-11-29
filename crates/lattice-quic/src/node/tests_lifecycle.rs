//! Harness tests of connection and stream lifetimes: drops, reuse, held transmits
//! (12-node.md, rules 5, 17, 18).

use super::harness::Harness;
use super::tests::{A, B, LIMIT, conn, connected, read, streams, write};
use super::{Cmd, Input, Signal, Value};
use lattice_transport::TransportError;
use std::time::Duration;

#[test]
fn a_dropped_reader_answers_its_read() {
    // The pending read gets its reply, so the owner forgets its reply sender.
    let mut h = super::harness::Harness::new();
    let (a, b) = connected(&mut h);
    let (_, sb) = streams(&mut h, a.key, b.key);
    let id = h.cmd(
        B,
        Cmd::Read {
            conn: sb.conn,
            stream: sb.id,
            max: 64,
        },
    );
    assert_eq!(h.take(B, id), None, "nothing to read yet");
    h.input(
        B,
        Input::Signal(Signal::RecvDropped {
            conn: sb.conn,
            stream: sb.id,
        }),
    );
    assert_eq!(
        h.take(B, id),
        Some(Value::Read(Err(TransportError::Closed)))
    );
}

#[test]
fn a_dropped_connection_outside_the_reuse_table_closes() {
    // 12-node.md, rule 18: only the reuse table keeps a connection without handles.
    let mut h = super::harness::Harness::new();
    let (peer, addr) = (h.peers[B].id, h.peers[B].addr);
    let accept = h.cmd(B, Cmd::Accept);
    let dial = h.cmd(A, Cmd::DialAt { peer, addr });
    let a = conn(h.wait(A, dial, LIMIT));
    let b = conn(h.wait(B, accept, LIMIT));
    h.input(
        A,
        Input::Signal(Signal::ConnDropped {
            conn: a.key,
            close: None,
        }),
    );
    let accept_bi = h.cmd(B, Cmd::AcceptBi { conn: b.key });
    assert_eq!(
        h.wait(B, accept_bi, LIMIT),
        Some(Value::Stream(Err(TransportError::Closed)))
    );
}

#[test]
fn a_dropped_connection_in_the_reuse_table_stays_open() {
    // D4.
    let mut h = super::harness::Harness::new();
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
    let mut h = super::harness::Harness::new();
    let (a, _) = connected(&mut h);
    let (peer, addr) = (h.peers[A].id, h.peers[A].addr);
    h.cmd(B, Cmd::AddPeer { peer, addr });
    let accept = h.cmd(A, Cmd::Accept);
    let dial = h.cmd(B, Cmd::DialAt { peer, addr });
    conn(h.wait(B, dial, LIMIT));
    let inbound = conn(h.wait(A, accept, LIMIT));
    assert_ne!(inbound.key, a.key);
    let again = h.cmd(A, Cmd::Connect { peer: a.peer });
    assert_eq!(conn(h.take(A, again)).key, a.key);
}

#[test]
fn a_held_transmit_goes_out_when_writable() {
    // 12-node.md, rule 5 and invariant 10.
    let mut h = super::harness::Harness::new();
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
        let mut got = Vec::new();
        while got.len() < sent.len() {
            let max = 64 * 1024;
            let id = h.cmd(B, Cmd::Read { conn: b.key, stream: sb.id, max });
            match h.wait(B, id, Duration::from_secs(60)) {
                Some(Value::Read(Ok(Some(bytes)))) => got.extend_from_slice(&bytes),
                other => proptest::prop_assert!(false, "want bytes, got {:?}", other),
            }
        }
        proptest::prop_assert_eq!(got, sent);
        for (i, key) in [(A, a.key), (B, b.key)] {
            let c = h.peers[i].node.conns.get(&key).expect("live");
            proptest::prop_assert_eq!(&c.lost, &None, "side {}", i);
        }
    }
}
