//! Harness tests of the inbound caps: a link peer, or all of them, can hold only so many
//! connections in their handshake or waiting for `accept` (12-node.md, rule 25;
//! 16-link-handshake.md, rule 53).

use super::harness::Harness;
use super::tests::{A, B};
use super::{
    CallId, Cmd, HANDSHAKE_DEADLINE, INBOUND_MAX, INBOUND_PER_PEER, INBOUND_TRUSTED, Input,
};
use crate::msg::Signal;
use lattice_link::LinkCall;
use lattice_transport::CloseReason;
use std::time::Duration;

/// Connections side `i` holds that are not lost.
fn live(h: &Harness, i: usize) -> usize {
    h.peers[i]
        .node
        .conns
        .values()
        .filter(|c| c.lost.is_none() && c.quinn.is_some())
        .count()
}

/// Side `i` starts `n` handshakes to side `j` on its link session, past the reuse table.
fn flood(h: &mut Harness, i: usize, j: usize, n: u64) {
    let node = h.peers[j].id;
    let peer = h.peers[i].node.link.peer_of(&node).expect("a link peer");
    for k in 0..n {
        let at = h.epoch + h.now;
        h.peers[i].node.dial(at, CallId(1_000_000 + k), node, peer);
    }
}

/// One link peer's Initial flood: past `INBOUND_PER_PEER` the endpoint refuses.
#[test]
fn an_inbound_flood_from_one_peer_is_capped() {
    let mut h = Harness::new();
    h.reach(A, B).expect("reached");
    h.run_for(Duration::from_millis(1500));
    flood(&mut h, A, B, 3 * INBOUND_PER_PEER as u64);
    h.run_for(Duration::from_secs(2));
    let held = live(&h, B);
    assert_eq!(held, INBOUND_PER_PEER, "case=per peer");
    assert!(h.peers[B].node.accepted.len() <= INBOUND_PER_PEER);
}

/// Many untrusted link peers' floods: past their share of `INBOUND_MAX` the endpoint
/// refuses.
#[test]
fn inbound_floods_from_many_peers_are_capped() {
    let mut h = Harness::new();
    let target = B;
    let peers = INBOUND_MAX / INBOUND_PER_PEER + 2;
    let mut sides = vec![A];
    for seed in 0..peers.saturating_sub(1) {
        sides.push(h.add(10 + u8::try_from(seed).expect("few peers")));
    }
    for &i in &sides {
        h.reach(i, target).expect("reached");
    }
    h.run_for(Duration::from_millis(1500));
    for &i in &sides {
        flood(&mut h, i, target, INBOUND_PER_PEER as u64);
    }
    h.run_for(Duration::from_secs(3));
    let shared = INBOUND_MAX - INBOUND_TRUSTED;
    assert_eq!(live(&h, target), shared, "case=the untrusted share");
}

/// Whether side `i`'s link holds side `j`.
fn holds(h: &Harness, i: usize, j: usize) -> bool {
    let link = &h.peers[i].node.link;
    link.peer_of(&h.peers[j].id).is_some_and(|p| link.holds(p))
}

/// Whether side `i` has a connection in its handshake, or one ended that quinn-proto
/// still drains.
fn in_handshake(h: &Harness, i: usize) -> bool {
    h.peers[i]
        .node
        .conns
        .values()
        .any(|c| !c.established && c.quinn.is_some())
}

fn draining(h: &Harness, i: usize) -> bool {
    h.peers[i]
        .node
        .conns
        .values()
        .any(|c| c.lost.is_some() && c.quinn.is_some())
}

/// 16-link-handshake.md, rule 33: the link holds a peer from a connection's first packet,
/// dialed or inbound, until quinn-proto drained it, so its `PeerAddr` never names another
/// node meanwhile.
#[test]
fn the_link_holds_a_peer_from_the_first_packet_until_quinn_drains() {
    let mut h = Harness::new();
    h.reach(A, B).expect("reached");
    h.run_for(Duration::from_millis(1500));
    assert!(!holds(&h, A, B) && !holds(&h, B, A), "case=before");
    h.cmd(B, Cmd::Accept);
    let peer = h.peers[B].id;
    h.cmd(A, Cmd::Connect { peer });
    let mut seen = [false, false];
    for _ in 0..300 {
        h.run_for(Duration::from_millis(1));
        for (i, j) in [(A, B), (B, A)] {
            if in_handshake(&h, i) {
                assert!(holds(&h, i, j), "case=handshake of side {i}");
                seen[i] = true;
            }
        }
    }
    assert_eq!(
        seen,
        [true, true],
        "case=both sides seen in their handshake"
    );
    let conn = *h.peers[A].node.conns.keys().next().expect("a connection");
    let reason = CloseReason::Refused;
    h.input(A, Input::Signal(Signal::Close { conn, reason }));
    let mut drained = false;
    for _ in 0..2_000 {
        h.run_for(Duration::from_millis(1));
        if draining(&h, A) {
            assert!(holds(&h, A, B), "case=draining");
            drained = true;
        }
    }
    assert!(drained, "case=a drain was seen");
    assert!(!holds(&h, A, B), "case=released after the drain");
}

/// Untrusted peers fill their share of `INBOUND_MAX`; a trusted peer still connects on the
/// reserve (12-node.md, rule 25).
#[test]
fn a_trusted_peer_connects_past_an_untrusted_flood() {
    let mut h = Harness::new();
    let target = B;
    let a_id = h.peers[A].id;
    h.cmd(target, Cmd::Link(LinkCall::Trust(vec![a_id])));
    let mut flooders = Vec::new();
    for seed in 0..INBOUND_MAX / INBOUND_PER_PEER {
        flooders.push(h.add(10 + u8::try_from(seed).expect("few peers")));
    }
    for &i in flooders.iter().chain([A].iter()) {
        h.reach(i, target).expect("reached");
    }
    h.run_for(Duration::from_millis(1500));
    for &i in &flooders {
        flood(&mut h, i, target, INBOUND_PER_PEER as u64);
    }
    h.run_for(Duration::from_secs(2));
    flood(&mut h, A, target, 1);
    h.run_for(Duration::from_secs(2));
    let up = h.peers[A]
        .node
        .conns
        .values()
        .any(|c| c.dialed && c.established && c.lost.is_none());
    assert!(up, "case=the trusted peer connects");
    assert!(live(&h, target) <= INBOUND_MAX, "case=in total");
}

/// An inbound handshake that never finishes, though its peer keeps sending, is closed at
/// `HANDSHAKE_DEADLINE` (12-node.md, rule 25).
#[test]
fn a_handshake_that_never_finishes_is_closed_at_the_deadline() {
    let mut h = Harness::new();
    h.reach(A, B).expect("reached");
    h.run_for(Duration::from_millis(1500));
    h.drop_from = Some(B);
    flood(&mut h, A, B, 1);
    h.run_for(Duration::from_secs(1));
    assert_eq!(live(&h, B), 1, "case=in its handshake");
    h.run_for(HANDSHAKE_DEADLINE);
    assert_eq!(live(&h, B), 0, "case=closed at the deadline");
}
