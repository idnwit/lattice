#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use std::net::SocketAddr;

fn relay_source(n: u8) -> Source {
    let relay: SocketAddr = "10.0.1.1:7000".parse().unwrap();
    Source::Relay(relay, crate::testkit::key(n).node_id())
}

fn at(secs: u64, ms: u64) -> Duration {
    Duration::from_secs(secs) + Duration::from_millis(ms)
}

/// Rule 14: the open share is 32 a second; then the node is under load until the window
/// rolls.
#[test]
fn the_open_share_runs_out_and_returns() {
    let mut b = Budget::default();
    let taken = (0..100).filter(|_| b.take_open(at(1, 0))).count();
    assert_eq!(taken, OPEN_SHARE as usize);
    assert!(b.take_open(at(2, 0)));
}

/// Rule 14: at most 4 a second per trusted NodeId, 32 in all.
#[test]
fn the_trusted_share_caps_each_node() {
    let mut b = Budget::default();
    let one = crate::testkit::key(1).node_id();
    let taken = (0..10).filter(|_| b.take_trusted(at(1, 0), one)).count();
    assert_eq!(taken, TRUSTED_PER_NODE as usize);
    let all = (2..40u8)
        .flat_map(|n| std::iter::repeat_n(crate::testkit::key(n).node_id(), 4))
        .filter(|n| b.take_trusted(at(1, 0), *n))
        .count();
    assert_eq!(all + 4, TRUSTED_SHARE as usize);
}

/// Rule 14: a tagged `ephemeral` is a replay the second time.
#[test]
fn a_cached_ephemeral_is_a_replay() {
    let mut b = Budget::default();
    assert!(!b.replayed_tag(&[1; 32]));
    assert!(b.replayed_tag(&[1; 32]));
    for n in 0..TAGGED_EPHEMERALS {
        let mut e = [0; 32];
        e[..8].copy_from_slice(&(n as u64 + 10).to_be_bytes());
        b.replayed_tag(&e);
    }
    assert!(!b.replayed_tag(&[1; 32]), "case=aged out of the cache");
}

/// Rule 22: one `UNKNOWN_INDEX` a second per source, 64 node-wide.
#[test]
fn unknown_index_is_rate_limited() {
    let mut b = Budget::default();
    assert!(b.allow_unknown_index(at(1, 0), relay_source(1)));
    assert!(!b.allow_unknown_index(at(1, 10), relay_source(1)));
    let others = (2..100u8)
        .filter(|n| b.allow_unknown_index(at(1, 20), relay_source(*n)))
        .count();
    assert_eq!(others + 1, UNKNOWN_INDEX_NODE as usize);
    assert!(b.allow_unknown_index(at(2, 0), relay_source(1)));
}
