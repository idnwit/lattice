#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use crate::harness::key;
use proptest::prelude::*;
use std::net::SocketAddr;

fn node(n: u16) -> (NodeId, [u8; 32]) {
    let mut seed = [0; 32];
    seed[..2].copy_from_slice(&n.to_be_bytes());
    seed[2] = 0xA5;
    let k = NodeKey::from_secret(lattice_key::SecretKeyBytes::new(seed));
    let id = k.node_id();
    // Rule 5 needs only one static key per NodeId here; the X25519 image is not used.
    (id, *id.as_bytes())
}

fn source(n: u8) -> Source {
    Source::V4([10, 0, 0, n])
}

fn meet(peers: &mut Peers, now: Duration, n: u16, src: u8) -> Result<PeerAddr, Refused> {
    meet_as(peers, now, n, src, false)
}

fn meet_as(
    peers: &mut Peers,
    now: Duration,
    n: u16,
    src: u8,
    dialed: bool,
) -> Result<PeerAddr, Refused> {
    meet_on(peers, now, (n, src, 4000), dialed)
}

fn meet_on(
    peers: &mut Peers,
    now: Duration,
    (n, src, port): (u16, u8, u16),
    dialed: bool,
) -> Result<PeerAddr, Refused> {
    let (id, statik) = node(n);
    let addr: SocketAddr = SocketAddr::from(([10, 0, 0, src], port));
    let m = Meet {
        node: id,
        statik,
        source: source(src),
        path: Path::direct(addr),
        dialed,
    };
    let mut dropped = Vec::new();
    peers.meet(now, &m, &mut dropped).map(|p| p.addr)
}

const LATER: Duration = Duration::from_secs(60);

/// Invariant 7, rule 34: a source evicts another source's unheld peer only when that one
/// holds more; with equal counts the newcomer's own source pays.
#[test]
fn one_source_cannot_evict_another_sources_peers() {
    let mut peers = Peers::default();
    for n in 0..512 {
        meet(&mut peers, Duration::ZERO, n, 1).unwrap();
        meet(&mut peers, Duration::ZERO, 1000 + n, 2).unwrap();
    }
    assert_eq!(peers.unheld(LATER), MAX_UNHELD);
    // Source 2 uses up its grace, so its next peer is born unheld.
    for n in 0..=GRACE_PER_SOURCE as u16 {
        meet(&mut peers, LATER, 3000 + n, 2).unwrap();
    }
    let of = |s: u8| {
        peers
            .iter()
            .filter(|(_, p)| p.source == source(s) && !p.held(LATER))
            .count()
    };
    assert_eq!((of(1), of(2)), (512, 512), "case=tie: its own source pays");
}

/// Invariant 7: a peer held by a dial is never evicted.
#[test]
fn a_dial_in_progress_is_never_evicted() {
    let mut peers = Peers::default();
    meet(&mut peers, Duration::ZERO, 0, 1).unwrap();
    let (held, _) = node(0);
    peers.get_mut(&held).unwrap().dial_until = Some(LATER + Duration::from_secs(5));
    for n in 1..2000 {
        meet(&mut peers, LATER, n, 1).unwrap();
    }
    assert!(peers.get(&held).is_some());
}

/// Invariant 8, rule 32: trusted NodeIds find a reserved address in a full shared pool.
#[test]
fn a_trusted_peer_gets_a_reserved_peer_addr() {
    fill_the_pool();
}

/// Invariant 8, rule 34: a pool whose peers are all held refuses the session.
#[test]
fn a_full_pool_refuses_the_session() {
    let mut peers = fill_the_pool();
    assert_eq!(meet(&mut peers, Duration::ZERO, 7000, 1), Err(Refused));
    assert_eq!(peers.len(), MAX_PEERS);
}

fn fill_the_pool() -> Peers {
    let me = key(99);
    let mut peers = Peers::default();
    for n in 0..(MAX_PEERS - MAX_TRUSTED) as u16 {
        let addr = meet(&mut peers, Duration::ZERO, n, (n % 200) as u8).unwrap();
        peers.get_mut(&node(n).0).unwrap().connections = 1;
        let _ = addr;
    }
    assert_eq!(
        meet(&mut peers, Duration::ZERO, 5000, 1),
        Err(Refused),
        "case=shared full"
    );
    let trusted: Vec<NodeId> = (6000..6000 + MAX_TRUSTED as u16)
        .map(|n| node(n).0)
        .collect();
    peers.trust(&me, trusted).unwrap();
    for n in 6000..6000 + MAX_TRUSTED as u16 {
        meet(&mut peers, Duration::ZERO, n, 1).unwrap();
        peers.get_mut(&node(n).0).unwrap().connections = 1;
    }
    assert_eq!(peers.len(), MAX_PEERS);
    peers
}

/// Rule 34: an untrusted newcomer to a full shared part never evicts a trusted peer, since
/// that frees no address it may take.
#[test]
fn an_untrusted_newcomer_never_evicts_a_trusted_peer() {
    let mut peers = fill_the_pool();
    for n in 6000..6000 + MAX_TRUSTED as u16 {
        peers.get_mut(&node(n).0).unwrap().connections = 0;
    }
    assert_eq!(meet(&mut peers, LATER, 7000, 1), Err(Refused));
    let trusted = (6000..6000 + MAX_TRUSTED as u16)
        .filter(|n| peers.get(&node(*n).0).is_some())
        .count();
    assert_eq!(trusted, MAX_TRUSTED, "case=every trusted peer stays");
}

/// Rules 33, 34: a newcomer that is held from birth (grace or a dial) evicts no one for the
/// unheld cap; it adds no unheld peer.
#[test]
fn a_held_newcomer_evicts_no_one() {
    let mut peers = Peers::default();
    for n in 0..MAX_UNHELD as u16 {
        meet(&mut peers, Duration::ZERO, n, 1).unwrap();
    }
    assert_eq!(peers.unheld(LATER), MAX_UNHELD);
    for n in 0..GRACE_PER_SOURCE as u16 {
        meet(&mut peers, LATER, 5000 + n, 2).unwrap();
    }
    let born = MAX_UNHELD + GRACE_PER_SOURCE;
    assert_eq!(peers.len(), born, "case=in grace");
    meet_as(&mut peers, LATER, 6000, 2, true).unwrap();
    assert_eq!(peers.len(), born + 1, "case=dialed");
    meet(&mut peers, LATER, 6001, 2).unwrap();
    assert_eq!(peers.len(), born + 1, "case=unheld: one is evicted");
}

/// Invariant 8, rule 32: a peer whose NodeId leaves the trusted set counts as shared.
#[test]
fn an_untrusted_peer_frees_the_reserve() {
    let me = key(99);
    let mut peers = Peers::default();
    let (t, _) = node(1);
    peers.trust(&me, vec![t]).unwrap();
    for n in 1..(MAX_PEERS - MAX_TRUSTED + 1) as u16 {
        meet(&mut peers, Duration::ZERO, n, (n % 200) as u8).unwrap();
        peers.get_mut(&node(n).0).unwrap().connections = 1;
    }
    peers.trust(&me, Vec::new()).unwrap();
    assert!(
        !peers.can_take(false),
        "case=the old trusted peer now fills the shared part"
    );
    assert!(peers.can_take(true));
}

/// Invariant 8: `trust` over the cap fails and keeps the old set.
#[test]
fn trust_over_the_cap_keeps_the_old_set() {
    let me = key(99);
    let mut peers = Peers::default();
    let (t, _) = node(1);
    peers.trust(&me, vec![t]).unwrap();
    let many: Vec<NodeId> = (100..100 + MAX_TRUSTED as u16 + 1)
        .map(|n| node(n).0)
        .collect();
    assert_eq!(peers.trust(&me, many), Err(Refused));
    assert!(peers.is_trusted(&t));
    assert!(peers.tag_key(&t).is_some());
}

/// Rule 33: at most 16 untrusted peers of one source in grace.
#[test]
fn grace_is_capped_per_source() {
    let mut peers = Peers::default();
    for n in 0..20 {
        meet(&mut peers, Duration::ZERO, n, 1).unwrap();
    }
    let in_grace = peers.iter().filter(|(_, p)| p.held(Duration::ZERO)).count();
    assert_eq!(in_grace, GRACE_PER_SOURCE);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Rules 37, 39: the direct-path index stays exact as paths move between peers, age out
    /// of a peer's list and leave with an evicted peer.
    #[test]
    fn the_direct_path_index_stays_exact(ops in prop::collection::vec((0u16..1300, 0u8..4, 0u16..6), 1..1500)) {
        let mut peers = Peers::default();
        for (i, op) in ops.into_iter().enumerate() {
            let now = LATER + Duration::from_millis(i as u64);
            meet_on(&mut peers, now, op, false).unwrap();
            index_matches(&peers)?;
        }
    }

    /// Invariant 8: addresses recycle as peers are evicted, never one a connection names,
    /// and they never run out while unheld peers can be evicted.
    #[test]
    fn peer_addrs_recycle_only_when_unnamed(ops in prop::collection::vec((0u16..3000, 0u8..8, any::<bool>()), 1..600)) {
        let mut peers = Peers::default();
        let mut named: BTreeMap<PeerAddr, NodeId> = BTreeMap::new();
        for (i, (n, src, connect)) in ops.into_iter().enumerate() {
            let now = LATER + Duration::from_millis(i as u64);
            let got = meet(&mut peers, now, n, src);
            prop_assert!(got.is_ok(), "case=op {i}: no address");
            let addr = got.unwrap();
            let id = node(n).0;
            if let Some(prev) = named.get(&addr) {
                prop_assert_eq!(*prev, id, "case=op {}: an address a connection names was reused", i);
            }
            if connect {
                peers.get_mut(&id).unwrap().connections = 1;
                named.insert(addr, id);
            }
            prop_assert_eq!(peers.node_at(addr), Some(id));
        }
    }

    /// Invariant 7 over address sources: a held peer is never evicted, and a source loses a
    /// peer to another one only when it holds more unheld peers than the newcomer's source.
    #[test]
    fn eviction_spares_held_peers_and_smaller_sources(ops in prop::collection::vec((0u16..1500, 0u8..6, any::<bool>()), 1..1500)) {
        let mut peers = Peers::default();
        for (i, (n, src, hold)) in ops.into_iter().enumerate() {
            let now = LATER + Duration::from_millis(i as u64);
            let held: Vec<NodeId> = peers.iter().filter(|(_, p)| p.held(now)).map(|(n, _)| *n).collect();
            let before: BTreeMap<Source, usize> = count(&peers, now);
            let new = peers.get(&node(n).0).is_none();
            meet(&mut peers, now, n, src).unwrap();
            for h in &held {
                prop_assert!(peers.get(h).is_some(), "case=op {i}: a held peer was evicted");
            }
            if new {
                let after = count(&peers, now);
                for (s, c) in &before {
                    let lost = *c > after.get(s).copied().unwrap_or(0);
                    if lost && *s != source(src) {
                        let own = before.get(&source(src)).copied().unwrap_or(0);
                        prop_assert!(*c > own, "case=op {i}: {s:?} lost a peer with {c} <= {own}");
                    }
                }
            }
            if hold {
                peers.get_mut(&node(n).0).unwrap().connections = 1;
            }
        }
    }
}

/// The direct-path index names exactly the peers whose paths hold each direct path.
fn index_matches(peers: &Peers) -> Result<(), TestCaseError> {
    let mut seen = BTreeMap::new();
    for (n, p) in peers.iter() {
        for path in p.paths.iter().filter(|q| matches!(q, Path::Direct(_))) {
            prop_assert!(
                seen.insert(*path, *n).is_none(),
                "case=a direct path in two peers"
            );
        }
    }
    prop_assert_eq!(&seen, &peers.by_direct);
    Ok(())
}

fn count(peers: &Peers, now: Duration) -> BTreeMap<Source, usize> {
    let mut out = BTreeMap::new();
    for (_, p) in peers.iter().filter(|(_, p)| !p.held(now)) {
        *out.entry(p.source).or_default() += 1;
    }
    out
}
