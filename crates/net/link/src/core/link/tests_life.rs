//! Session life on `harness::Pipe`: rekeys, key life, the hard age (16-link-handshake.md ›
//! Invariant 19; rules 24–27).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{INIT, QUIC, direct_pair, kind, peer, sent};
use super::*;
use crate::harness::Fate;

/// Runs `d`, sending QUIC and a record both ways every second.
fn chatter(p: &mut super::tests::Pipe, a: usize, b: usize, d: Duration) {
    let end = p.now() + d;
    while p.now() < end {
        for (i, j) in [(a, b), (b, a)] {
            let Some(to) = peer(p, i, j) else {
                continue;
            };
            p.send_quic(i, to, QUIC);
            let now = p.now();
            if let Some(t) = p.core(i).unwrap().send_record(now, to) {
                let from = p.addr(i).unwrap();
                p.inject(from, t.to(), t.bytes().to_vec());
            }
        }
        p.run_for(Duration::from_secs(1));
    }
}

/// Rule 24: the initiator rekeys a held peer at `REKEY_AFTER`; the peer keeps its address.
#[test]
fn a_held_peer_rekeys_after_rekey_after() {
    let (mut p, a, b) = direct_pair();
    let before = (peer(&mut p, a, b), peer(&mut p, b, a));
    let inits = sent(&p, INIT).len();
    chatter(&mut p, a, b, Duration::from_secs(125));
    let after = sent(&p, INIT);
    assert_eq!(after.len(), inits + 1, "case=one rekey INIT");
    assert_eq!(
        after.last().unwrap().from,
        p.addr(a).unwrap(),
        "case=by the initiator"
    );
    assert_eq!((peer(&mut p, a, b), peer(&mut p, b, a)), before);
    p.quic(b);
    chatter(&mut p, a, b, Duration::from_secs(2));
    assert!(!p.quic(b).is_empty());
}

/// Invariant 19, rule 25: with every `INIT` dropped, no session sends past
/// `REJECT_AFTER_MAX`, though records flow.
#[test]
fn a_session_stops_sending_at_its_hard_age() {
    let (mut p, a, b) = direct_pair();
    p.set_filter(|f| {
        if kind(f) == INIT {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    chatter(&mut p, a, b, Duration::from_secs(350));
    let pa = peer(&mut p, a, b).unwrap();
    let now = p.now();
    assert!(
        p.core(a).unwrap().send(now, pa, QUIC).is_some(),
        "case=before the hard age"
    );
    chatter(&mut p, a, b, Duration::from_secs(15));
    let now = p.now();
    assert_eq!(
        p.core(a).unwrap().send(now, pa, QUIC),
        None,
        "case=past the hard age"
    );
    assert_eq!(peer(&mut p, a, b), Some(pa), "case=the peer stays");
}

/// Invariant 19, rule 29: a hard-aged held peer re-handshakes after 1, 2, 4, 5 s, then every
/// 5 s, until its connection idles out; then the INITs stop.
#[test]
fn a_hard_aged_peer_rehandshakes_until_its_connection_idles_out() {
    let (mut p, a, b) = direct_pair();
    p.set_filter(|f| {
        if kind(f) == INIT {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    p.run_for(Duration::from_secs(361));
    let a_addr = p.addr(a).unwrap();
    let from_a = |p: &super::tests::Pipe| sent(p, INIT).iter().filter(|f| f.from == a_addr).count();
    let start = from_a(&p);
    p.run_for(Duration::from_secs(30));
    let retries = from_a(&p) - start;
    assert!(
        (6..=9).contains(&retries),
        "case=1, 2, 4, 5, then every 5 s: {retries}"
    );
    let pa = peer(&mut p, a, b).unwrap();
    let now = p.now();
    p.core(a).unwrap().release(now, pa);
    p.run_for(Duration::from_secs(10));
    let stopped = from_a(&p);
    p.run_for(Duration::from_secs(60));
    assert_eq!(from_a(&p), stopped, "case=unheld: no more INITs");
}

/// Rule 25: an unheld session's keys die at `REJECT_AFTER`; no rekey.
#[test]
fn an_unheld_session_dies_at_reject_after() {
    let mut p = super::tests::Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let reached = super::tests::reach(&mut p, a, b).unwrap();
    let inits = sent(&p, INIT).len();
    p.run_for(Duration::from_secs(179));
    let now = p.now();
    assert!(p.core(a).unwrap().send(now, reached.peer(), QUIC).is_some());
    p.run_for(Duration::from_secs(2));
    let now = p.now();
    assert_eq!(p.core(a).unwrap().send(now, reached.peer(), QUIC), None);
    assert_eq!(
        sent(&p, INIT).len(),
        inits,
        "case=no rekey for an unheld peer"
    );
}

/// Rule 27: a completed handshake for a peer with connections pokes them, on both sides.
#[test]
fn a_new_session_pokes_held_connections() {
    let (mut p, a, b) = direct_pair();
    p.outputs(a);
    p.outputs(b);
    let a_id = p.id(a).unwrap();
    let a_addr = p.addr(a).unwrap();
    let b_addr = p.addr(b).unwrap();
    let call = CallId::new(3);
    p.command(
        a,
        call,
        LinkCall::Reach {
            node: p.id(b).unwrap(),
            addr: b_addr,
            pin: None,
        },
    );
    p.run_for(Duration::from_secs(1));
    let poked = |out: Vec<LinkOutput>| {
        out.iter()
            .any(|o| matches!(o, LinkOutput::Status { poke: true, .. }))
    };
    assert!(poked(p.outputs(a)), "case=initiator");
    assert!(poked(p.outputs(b)), "case=responder");
    let _ = (a_id, a_addr);
}

/// Rule 25: dead keys admit no QUIC, even before the tick that ends their session.
#[test]
fn dead_keys_admit_no_quic_between_ticks() {
    let mut p = super::tests::Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let pa = super::tests::reach(&mut p, a, b).unwrap().peer();
    p.send_quic(a, pa, QUIC);
    p.run_for(Duration::from_millis(100));
    let now = p.now();
    let quic = p.core(a).unwrap().send(now, pa, QUIC).unwrap();
    let from = p.addr(a).unwrap();
    let at = |s| Duration::from_secs(s);
    assert!(
        p.datagram_late(b, at(1), from, quic.bytes()).is_some(),
        "case=live keys"
    );
    assert_eq!(
        p.datagram_late(b, at(180), from, quic.bytes()),
        None,
        "case=unheld, past REJECT_AFTER"
    );
}

/// Rule 25: a held session past `REJECT_AFTER` and silent for `SURVIVE_OUTAGE` has dead keys;
/// a record on them, before the tick that ends the session, does not revive it.
#[test]
fn dead_keys_open_no_record_between_ticks() {
    let (mut p, a, b) = direct_pair();
    let pa = peer(&mut p, a, b).unwrap();
    p.send_quic(a, pa, QUIC);
    p.run_for(Duration::from_millis(100));
    let now = p.now();
    let record = p.core(a).unwrap().send_record(now, pa).unwrap();
    let quic = p.core(a).unwrap().send(now, pa, QUIC).unwrap();
    let from = p.addr(a).unwrap();
    let late = Duration::from_secs(300);
    assert!(
        p.datagram_late(b, Duration::from_secs(1), from, quic.bytes())
            .is_some(),
        "case=live keys"
    );
    p.datagram_late(b, late, from, record.bytes());
    assert_eq!(
        p.datagram_late(b, late, from, quic.bytes()),
        None,
        "case=held, silent past SURVIVE_OUTAGE"
    );
}
