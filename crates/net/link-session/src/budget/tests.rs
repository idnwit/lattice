#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use proptest::prelude::*;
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

/// Rule 22: a source's proven `INIT` in the same window never resets its `UNKNOWN_INDEX`
/// count.
#[test]
fn a_proven_init_never_resets_the_unknown_index_count() {
    let mut b = Budget::default();
    let s = relay_source(1);
    assert!(b.allow_unknown_index(at(1, 0), s));
    b.take_proven(at(1, 10), s);
    assert!(!b.allow_unknown_index(at(1, 20), s));
}

proptest! {
    /// Invariant 3, rule 17: with `k` attacker sources flooding the proven share through
    /// one relay, a first contact still gets min(8, 64 / (k + 1)) `INIT`s a second, in every
    /// window after the first.
    #[test]
    fn first_contact_gets_its_fair_share(k in 1u8..60, burst in 8u32..40, order in any::<u64>()) {
        let mut b = Budget::default();
        let newcomer = relay_source(200);
        let sources: Vec<Source> = (0..k).map(relay_source).collect();
        for secs in 1..4u64 {
            let mut got = 0;
            for round in 0..burst {
                for s in &sources {
                    b.take_proven(at(secs, u64::from(round)), *s);
                }
                // The newcomer's INITs come at some point of the window, all at once.
                if u64::from(round) == order % u64::from(burst) {
                    for _ in 0..SOURCE_INITS + 2 {
                        if b.take_proven(at(secs, u64::from(round)), newcomer) {
                            got += 1;
                        }
                    }
                }
            }
            if secs > 1 {
                let fair = (64 / (u32::from(k) + 1)).clamp(1, SOURCE_INITS);
                prop_assert!(got >= fair, "case=secs {secs}: got {got}, fair {fair}");
            }
        }
    }
}
