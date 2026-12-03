//! The handshake's DoS defense on `harness::Pipe` (16-link-handshake.md › Invariants 2, 3).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{COOKIE_REPLY, INIT, Pipe, RESP, flood, flood_via, reach_at, remac, sent};
use super::*;
use crate::harness::Fate;
use lattice_relay_proto::INIT_LEN;
use proptest::prelude::*;

fn spoofed(k: u32) -> SocketAddr {
    let [_, x, y, z] = k.to_be_bytes();
    SocketAddr::from(([10, x.max(70), y, z], 9000))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Invariant 2, rules 13–15: a message without a valid `mac1` costs no state and no
    /// reply; under load an `INIT` without `mac2` costs no Diffie-Hellman, only a
    /// `COOKIE_REPLY`, and at most 4 `tag` hashes.
    #[test]
    fn a_spoofed_flood_costs_no_diffie_hellman(
        n in 1u32..200,
        junk in prop::collection::vec(any::<u8>(), INIT_LEN..=INIT_LEN),
        mac1_ok in any::<bool>(),
    ) {
        let mut p = Pipe::new();
        let b = p.add_node(2, None);
        let b_id = p.id(b).unwrap();
        let addr = p.addr(b).unwrap();
        flood(&mut p, b, 32);
        p.run_for(Duration::from_millis(50));
        let dh = p.core(b).unwrap().work().dh;
        let replies_before = p.log().iter().filter(|f| f.from == addr).count();
        for k in 0..n {
            let mut init = junk.clone();
            init[0] = INIT;
            init[1..5].copy_from_slice(&k.to_be_bytes());
            if mac1_ok {
                remac(&mut init, &b_id);
            }
            p.inject(spoofed(k), addr, init);
        }
        p.run_for(Duration::from_millis(50));
        let core = p.core(b).unwrap();
        prop_assert_eq!(core.work().dh, dh, "case=no Diffie-Hellman under load");
        prop_assert!(core.work().tags <= 4 * u64::from(n));
        prop_assert_eq!(core.slot_count(), 0);
        let replies: Vec<u8> = p.log().iter().filter(|f| f.from == addr).skip(replies_before)
            .map(|f| f.bytes[0]).collect();
        if mac1_ok {
            prop_assert!(replies.iter().all(|k| *k == COOKIE_REPLY));
            prop_assert_eq!(replies.len(), n as usize);
        } else {
            prop_assert!(replies.is_empty(), "case=no reply without mac1");
        }
    }
}

/// A relay; `b` homed there, trusting `a`; `a` homed there too.
fn relay_trio(trust: bool) -> (Pipe, usize, usize, usize) {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let (a, b) = (p.add_node(1, Some(r)), p.add_node(2, Some(r)));
    p.run_for(Duration::from_secs(1));
    let set = if trust {
        vec![p.id(a).unwrap()]
    } else {
        Vec::new()
    };
    p.command(b, CallId::new(9), LinkCall::Trust(set.clone()));
    p.command(a, CallId::new(9), LinkCall::Trust(vec![p.id(b).unwrap()]));
    (p, r, a, b)
}

/// Invariant 3, rules 14, 17: a trusted pair handshakes through a relay while the responder
/// is flooded; its `INIT` takes the trusted share at once, without a cookie round.
#[test]
fn a_trusted_peer_reconnects_through_a_flooded_relay() {
    let (mut p, r, a, b) = relay_trio(true);
    let relay = p.relay(r).unwrap().0;
    flood_via(&mut p, b, relay, 40);
    p.run_for(Duration::from_millis(20));
    let reached = reach_at(&mut p, a, b, relay, None).unwrap();
    assert_eq!(reached.kind(), PathKind::Relay);
    assert_eq!(p.core(b).unwrap().trusted_taken(), 1);
}

/// Invariant 3: a NodeId the host does not trust never takes the trusted share; it still
/// gets through on the proven share after a cookie.
#[test]
fn an_untrusted_key_never_takes_the_trusted_share() {
    let (mut p, r, a, b) = relay_trio(false);
    let relay = p.relay(r).unwrap().0;
    flood_via(&mut p, b, relay, 40);
    p.run_for(Duration::from_millis(20));
    assert!(reach_at(&mut p, a, b, relay, None).is_ok());
    assert_eq!(p.core(b).unwrap().trusted_taken(), 0);
    assert!(
        !sent(&p, COOKIE_REPLY).is_empty(),
        "case=it went through a cookie"
    );
}

/// Invariant 3, rule 14: a replayed tagged `INIT` falls through to the proven share: without
/// `mac2` it gets a `COOKIE_REPLY`.
#[test]
fn a_replayed_tag_falls_through_to_the_proven_share() {
    let (mut p, r, a, b) = relay_trio(true);
    let relay = p.relay(r).unwrap().0;
    // Catch one tagged INIT from a to b on its way through the relay.
    p.set_filter(move |f| {
        if super::tests::kind(f) == INIT && f.from == relay {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    p.command(
        a,
        CallId::new(7),
        LinkCall::Reach {
            node: p.id(b).unwrap(),
            addr: relay,
            pin: None,
        },
    );
    p.run_for(Duration::from_millis(100));
    p.clear_filter();
    let recv = p
        .log()
        .iter()
        .rev()
        .find(|f| super::tests::kind(f) == INIT && f.from == relay)
        .unwrap()
        .clone();
    flood_via(&mut p, b, relay, 40);
    p.run_for(Duration::from_millis(20));
    let b_addr = p.addr(b).unwrap();
    let from_b = |p: &Pipe, k: u8| sent(p, k).iter().filter(|f| f.from == b_addr).count();
    let cookies = from_b(&p, COOKIE_REPLY);
    p.inject(recv.from, recv.to, recv.bytes.clone());
    p.run_for(Duration::from_millis(20));
    assert_eq!(p.core(b).unwrap().trusted_taken(), 1, "case=the first one");
    let resps = from_b(&p, RESP);
    p.inject(recv.from, recv.to, recv.bytes);
    p.run_for(Duration::from_millis(20));
    assert_eq!(p.core(b).unwrap().trusted_taken(), 1, "case=the replay");
    assert_eq!(from_b(&p, RESP), resps);
    assert_eq!(from_b(&p, COOKIE_REPLY), cookies + 1);
}

/// Invariant 2, rule 14: under load a `tag` is checked only against the keys its source
/// names: none from an address no trusted peer uses, one on a relay path.
#[test]
fn a_tag_check_tries_only_the_sources_keys() {
    let (mut p, r, a, b) = relay_trio(true);
    let relay = p.relay(r).unwrap().0;
    flood_via(&mut p, b, relay, 40);
    p.run_for(Duration::from_millis(20));
    let tags = p.core(b).unwrap().work().tags;
    assert_eq!(tags, 0, "case=raw INITs from unknown addresses");
    assert!(reach_at(&mut p, a, b, relay, None).is_ok());
    assert_eq!(
        p.core(b).unwrap().work().tags,
        1,
        "case=one key on a relay path"
    );
}
