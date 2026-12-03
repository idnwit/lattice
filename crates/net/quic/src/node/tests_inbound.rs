//! Harness tests of the inbound caps: a link peer, or all of them, can hold only so many
//! connections in their handshake or waiting for `accept` (12-node.md, rule 25;
//! 16-link-handshake.md, rule 53).

use super::harness::Harness;
use super::tests::{A, B};
use super::{CallId, INBOUND_MAX, INBOUND_PER_PEER};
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

/// Many link peers' floods: past `INBOUND_MAX` in all the endpoint refuses.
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
    assert_eq!(live(&h, target), INBOUND_MAX, "case=in total");
}
