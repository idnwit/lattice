//! Two-`LinkCore` handshake tests on `harness::Pipe` (16-link-handshake.md › Invariants 1,
//! 4–6, 9, 10, 17, 18).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::crypto::{mac, mac1_key};

use super::noise::{self, Hello};
use super::*;
pub(super) use crate::harness::{Fate, Flight, Pipe};
use lattice_relay_proto::{INIT_LEN, RelayMsg, decode};
use proptest::prelude::*;

/// A QUIC short-header datagram.
pub(super) const QUIC: &[u8] = &[0x40; 40];
pub(super) const INIT: u8 = 0x33;
pub(super) const RESP: u8 = 0x34;
pub(super) const DATA: u8 = 0x35;
pub(super) const COOKIE_REPLY: u8 = 0x36;
pub(super) const UNKNOWN_INDEX: u8 = 0x37;

/// The link frame or QUIC datagram in `bytes`: unwrapped from `SEND` and `RECV`.
pub(super) fn inner(bytes: &[u8]) -> &[u8] {
    match decode(bytes) {
        Ok(RelayMsg::Send { packet, .. } | RelayMsg::Recv { packet, .. }) => packet,
        _ => bytes,
    }
}

/// The first byte of the inner datagram.
pub(super) fn kind(f: &Flight) -> u8 {
    inner(&f.bytes).first().copied().unwrap_or(0)
}

/// The flights of `kind` so far.
pub(super) fn sent(p: &Pipe, kind_: u8) -> Vec<Flight> {
    p.log()
        .iter()
        .filter(|f| kind(f) == kind_)
        .cloned()
        .collect()
}

/// Runs a `reach` from node `i` to node `j` at `addr` until its reply comes.
pub(super) fn reach_at(
    p: &mut Pipe,
    i: usize,
    j: usize,
    addr: SocketAddr,
    pin: Option<NodeId>,
) -> Result<Reached, TransportError> {
    let call = CallId::new(p.now().as_nanos() as u64);
    let node = p.id(j).unwrap();
    p.command(i, call, LinkCall::Reach { node, addr, pin });
    for _ in 0..80 {
        p.run_for(Duration::from_millis(100));
        for out in p.outputs(i) {
            if let LinkOutput::Reply {
                call: c,
                reply: LinkReply::Reached(r),
            } = out
                && c == call
            {
                return r;
            }
        }
    }
    panic!("no reply to the reach");
}

/// `reach` from `i` to `j` at `j`'s own address.
pub(super) fn reach(p: &mut Pipe, i: usize, j: usize) -> Result<Reached, TransportError> {
    let addr = p.addr(j).unwrap();
    reach_at(p, i, j, addr, None)
}

/// The `PeerAddr` node `i` gave node `j`.
pub(super) fn peer(p: &mut Pipe, i: usize, j: usize) -> Option<PeerAddr> {
    let id = p.id(j).unwrap();
    p.core(i).unwrap().peer_of(&id)
}

/// Two direct-only nodes with a confirmed session, each holding the other.
pub(super) fn direct_pair() -> (Pipe, usize, usize) {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let reached = reach(&mut p, a, b).unwrap();
    p.run_for(Duration::from_millis(100));
    let (pa, pb) = (reached.peer(), peer(&mut p, b, a).unwrap());
    let now = p.now();
    p.core(a).unwrap().hold(now, pa);
    p.core(b).unwrap().hold(now, pb);
    (p, a, b)
}

/// Recomputes `mac1` of an `INIT` to `receiver` after its bytes changed.
pub(super) fn remac(bytes: &mut [u8], receiver: &NodeId) {
    let key = mac1_key(&receiver.x25519_public().unwrap());
    let at = INIT_LEN - 32;
    let m = mac(&key, &[&bytes[..at]]);
    bytes[at..at + 16].copy_from_slice(&m);
}

/// An `INIT` from the key of seed `seed` that names `node` in its payload.
pub(super) fn forged_init(seed: u8, node: NodeId, to: &NodeId, counter: u32) -> Vec<u8> {
    let k = crate::harness::key(seed);
    let responder = to.x25519_public().unwrap();
    let hello = Hello::new(node, 99, counter);
    let draw = Draw::new(Entropy::Seeded([seed; 32]));
    let sender = SessionIndex::from_bytes(counter.to_be_bytes());
    let (_, parts) = noise::start_init(
        draw,
        k.x25519_secret().as_bytes(),
        &responder,
        &hello,
        sender,
    )
    .unwrap();
    let mut out = Vec::new();
    LinkMsg::Init(noise::finish_init(&parts, [0; 8], &responder, None)).encode(&mut out);
    out
}

/// Invariant 1: no peer, `PeerAddr` or path at the responder before key confirmation.
#[test]
fn no_peer_addr_before_confirmation() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    p.set_filter(|f| {
        if kind(f) == DATA {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let reached = reach(&mut p, a, b).unwrap();
    p.run_for(Duration::from_secs(1));
    assert_eq!(peer(&mut p, b, a), None, "case=half-open");
    assert_eq!(p.core(b).unwrap().peer_count(), 0);
    let a_addr = p.addr(a).unwrap();
    p.inject(a_addr, p.addr(b).unwrap(), QUIC.to_vec());
    p.run_for(Duration::from_millis(100));
    assert!(p.quic(b).is_empty(), "case=QUIC before confirmation");
    p.clear_filter();
    p.send_quic(a, reached.peer(), QUIC);
    p.run_for(Duration::from_millis(100));
    assert!(peer(&mut p, b, a).is_some(), "case=confirmed");
    assert_eq!(p.quic(b).len(), 1);
}

/// Invariant 17 and rule 7: `accept` yields the NodeId whose key ran the handshake, and an
/// `INIT` whose `static` is not the image of its NodeId is dropped before any state.
#[test]
fn an_init_whose_static_is_not_its_node_id_is_dropped() {
    let (mut p, a, b) = direct_pair();
    let pb = peer(&mut p, b, a).unwrap();
    assert_eq!(p.core(b).unwrap().node_of(pb), p.id(a));
    let (b_id, c_id) = (p.id(b).unwrap(), crate::harness::key(3).node_id());
    let slots = p.core(b).unwrap().slot_count();
    let dh = p.core(b).unwrap().work().dh;
    let init = forged_init(1, c_id, &b_id, 1);
    p.inject("10.9.0.1:4000".parse().unwrap(), p.addr(b).unwrap(), init);
    p.run_for(Duration::from_millis(100));
    assert_eq!(
        p.core(b).unwrap().work().dh,
        dh + 4,
        "case=it reached the handshake"
    );
    assert_eq!(p.core(b).unwrap().slot_count(), slots);
    assert!(sent(&p, RESP).len() == 1, "case=no RESP to the forged INIT");
}

/// Invariant 5, rule 5: a low-order `ephemeral` aborts the handshake: no `RESP`, no state.
#[test]
fn a_low_order_ephemeral_aborts() {
    let mut p = Pipe::new();
    let b = p.add_node(2, None);
    let b_id = p.id(b).unwrap();
    for (case, point) in [
        ("zero", [0; 32]),
        ("one", {
            let mut one = [0; 32];
            one[0] = 1;
            one
        }),
    ] {
        let mut init = forged_init(1, crate::harness::key(1).node_id(), &b_id, 1);
        init[5..37].copy_from_slice(&point);
        remac(&mut init, &b_id);
        p.inject("10.9.0.1:4000".parse().unwrap(), p.addr(b).unwrap(), init);
        p.run_for(Duration::from_millis(100));
        assert_eq!(p.core(b).unwrap().slot_count(), 0, "case={case}");
        assert!(sent(&p, RESP).is_empty(), "case={case}");
    }
}

/// Invariant 5, rule 5: while `A`'s peer lives, an `INIT` that names `−A` (same static
/// key) is dropped.
#[test]
fn a_negated_node_id_never_shares_a_peer() {
    let (mut p, a, b) = direct_pair();
    let a_id = p.id(a).unwrap();
    let mut neg = *a_id.as_bytes();
    neg[31] ^= 0x80;
    let neg = NodeId::try_from_bytes(neg).unwrap();
    assert_eq!(neg.x25519_public().unwrap(), a_id.x25519_public().unwrap());
    let b_id = p.id(b).unwrap();
    let resps = sent(&p, RESP).len();
    let init = forged_init(1, neg, &b_id, 50);
    p.inject(p.addr(a).unwrap(), p.addr(b).unwrap(), init);
    p.run_for(Duration::from_millis(100));
    assert_eq!(sent(&p, RESP).len(), resps, "case=no RESP");
    assert_eq!(peer(&mut p, b, a).map(|_| 1), Some(1));
    assert_eq!(p.core(b).unwrap().peer_of(&neg), None);
}

/// Invariant 4, rule 18: a replayed `INIT` opens nothing.
#[test]
fn a_replayed_init_opens_nothing() {
    let (mut p, a, b) = direct_pair();
    let init = sent(&p, INIT).pop().unwrap();
    let (resps, slots) = (sent(&p, RESP).len(), p.core(b).unwrap().slot_count());
    p.inject(init.from, init.to, init.bytes);
    p.run_for(Duration::from_millis(100));
    assert_eq!(sent(&p, RESP).len(), resps);
    assert_eq!(p.core(b).unwrap().slot_count(), slots);
    let _ = a;
}

/// Invariant 4, rule 21: a replayed `DATA`, here from a new address, moves no path and
/// opens nothing.
#[test]
fn a_replayed_data_moves_no_path() {
    let (mut p, a, b) = direct_pair();
    let data = sent(&p, DATA)
        .into_iter()
        .find(|f| f.to == p.addr(b).unwrap())
        .unwrap();
    let elsewhere: SocketAddr = "10.9.0.7:5000".parse().unwrap();
    p.inject(elsewhere, data.to, data.bytes.clone());
    p.inject(data.from, data.to, data.bytes);
    p.run_for(Duration::from_millis(100));
    p.inject(elsewhere, p.addr(b).unwrap(), QUIC.to_vec());
    p.run_for(Duration::from_millis(100));
    assert!(p.quic(b).is_empty(), "case=no path at the new address");
    let pa = peer(&mut p, a, b).unwrap();
    p.send_quic(a, pa, QUIC);
    p.run_for(Duration::from_millis(100));
    assert_eq!(p.quic(b).len(), 1, "case=the old path still works");
}

/// Invariant 4, rule 18: a wall clock step back blocks no handshake, and the replay check
/// still holds after it: the held peer rekeys an hour "earlier", and its first `INIT`
/// replayed then gets no `RESP`.
#[test]
fn a_clock_step_back_still_handshakes() {
    let (mut p, a, b) = direct_pair();
    let (a_addr, b_addr, a_id) = (p.addr(a).unwrap(), p.addr(b).unwrap(), p.id(a).unwrap());
    let first = sent(&p, INIT)
        .into_iter()
        .find(|f| f.from == a_addr)
        .unwrap();
    let now = p.now();
    let before = p.core(b).unwrap().send_pair(now, &a_id).unwrap();
    p.skew_wall(-3_600_000);
    p.run_for(Duration::from_secs(125));
    let now = p.now();
    let after = p.core(b).unwrap().send_pair(now, &a_id).unwrap();
    assert_ne!(after, before, "case=a rekey after the step back");
    let resps = |p: &Pipe| sent(p, RESP).iter().filter(|f| f.from == b_addr).count();
    let answered = resps(&p);
    p.inject(first.from, first.to, first.bytes);
    p.run_for(Duration::from_millis(100));
    assert_eq!(resps(&p), answered, "case=the first INIT is a replay");
}

/// Invariant 6: no link reply is bigger than its request, on real `LinkCore` replies.
#[test]
fn no_link_reply_is_bigger_than_its_request() {
    let (mut p, a, b) = direct_pair();
    // UNKNOWN_INDEX: a DATA for an index b does not know.
    let mut data = sent(&p, DATA).pop().unwrap();
    data.bytes[1..5].copy_from_slice(&[9, 9, 9, 9]);
    p.inject(data.from, p.addr(b).unwrap(), data.bytes);
    // COOKIE_REPLY: b under load.
    flood(&mut p, b, 40);
    let c = p.add_node(3, None);
    assert!(reach(&mut p, c, b).is_ok(), "case=through a cookie");
    let biggest = |k: u8| sent(&p, k).iter().map(|f| f.bytes.len()).max().unwrap();
    let smallest = |k: u8| sent(&p, k).iter().map(|f| f.bytes.len()).min().unwrap();
    assert!(biggest(RESP) <= smallest(INIT));
    assert!(biggest(COOKIE_REPLY) <= smallest(INIT));
    assert!(biggest(UNKNOWN_INDEX) <= smallest(DATA));
    let _ = a;
}

/// Fills node `i`'s open share: `n` `INIT`s with a valid `mac1` from spoofed sources.
pub(super) fn flood(p: &mut Pipe, i: usize, n: u8) {
    let to = p.id(i).unwrap();
    let addr = p.addr(i).unwrap();
    for k in 0..n {
        let mut init = vec![INIT; INIT_LEN];
        init[1..5].copy_from_slice(&[k, 1, 2, 3]);
        remac(&mut init, &to);
        let from = SocketAddr::from(([10, 66, 0, k], 9000));
        p.inject(from, addr, init);
    }
}

/// Fills node `i`'s open share through relay `relay`: `n` `INIT`s with a valid `mac1` in
/// `RECV`s from as many NodeIds, as the relay forwards them.
pub(super) fn flood_via(p: &mut Pipe, i: usize, relay: SocketAddr, n: u8) {
    let to = p.id(i).unwrap();
    let addr = p.addr(i).unwrap();
    for k in 0..n {
        let mut init = vec![INIT; INIT_LEN];
        init[1..5].copy_from_slice(&[k, 1, 2, 3]);
        remac(&mut init, &to);
        let src = crate::harness::key(100 + k % 50).node_id();
        let mut recv = Vec::new();
        lattice_relay_proto::encode(&RelayMsg::Recv { src, packet: &init }, &mut recv);
        p.inject(relay, addr, recv);
    }
}

/// Invariant 9, rule 35: a known NodeId keeps its `PeerAddr` across a new port and a new
/// session.
#[test]
fn a_new_port_maps_to_the_same_peer() {
    let (mut p, a, b) = direct_pair();
    let before = peer(&mut p, b, a).unwrap();
    let moved = p.add_node_at(1, None, "10.0.0.1:4999".parse().unwrap());
    assert!(reach(&mut p, moved, b).is_ok());
    p.run_for(Duration::from_millis(100));
    assert_eq!(peer(&mut p, b, a), Some(before));
}

/// Rule 37; 13-path-control.md, rule 21: a peer that handshakes from a new port (a deck
/// that bound again) gets QUIC there at once, while its old path still looks alive.
#[test]
fn a_handshake_from_a_new_port_becomes_the_current_path() {
    let (mut p, a, b) = direct_pair();
    p.run_for(Duration::from_secs(2));
    let moved = p.add_node_at(1, None, "10.0.0.1:4999".parse().unwrap());
    assert!(reach(&mut p, moved, b).is_ok());
    p.run_for(Duration::from_millis(100));
    let pb = peer(&mut p, b, a).unwrap();
    p.send_quic(b, pb, QUIC);
    p.run_for(Duration::from_millis(100));
    assert_eq!(p.quic(moved).len(), 1, "case=to the new port");
    assert!(p.quic(a).is_empty(), "case=not to the old one");
}

/// Rules 18, 37: a copy of an `INIT` replayed from an address an attacker holds gets a
/// session there, but never the current path: only a sealed `PONG` from that address to
/// our `PING` moves a peer to a new address.
#[test]
fn a_replayed_init_never_moves_the_current_path() {
    let (mut p, a, b) = direct_pair();
    p.run_for(Duration::from_secs(2));
    let (aa, ab) = (p.addr(a).unwrap(), p.addr(b).unwrap());
    let evil: SocketAddr = "10.9.0.66:4000".parse().unwrap();
    // The attacker holds `a`'s `INIT` back and sends its copy first.
    p.set_filter(move |f: &Flight| {
        if f.from == aa && f.to == ab && kind(f) == INIT {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let mark = p.log().len();
    let (ida, idb) = (p.id(a).unwrap(), p.id(b).unwrap());
    let now = p.now();
    p.core(a).unwrap().start_attempt(now, idb, None);
    p.feed(a, Input::Timer);
    let init = p.log()[mark..]
        .iter()
        .find(|f| f.from == aa && kind(f) == INIT)
        .unwrap()
        .bytes
        .clone();
    p.clear_filter();
    let mark = p.log().len();
    p.inject(evil, ab, init);
    p.run_for(Duration::from_millis(50));
    let resp = p.log()[mark..]
        .iter()
        .find(|f| f.to == evil && kind(f) == RESP)
        .expect("the copy is answered")
        .bytes
        .clone();
    p.inject(ab, aa, resp);
    p.run_for(Duration::from_millis(300));
    let current = p.core(b).unwrap().current_path(&ida);
    assert_eq!(current, Some(Path::direct(aa)));
}

/// Invariant 10, rule 23: `UNKNOWN_INDEX` only starts a handshake; a forged one from
/// elsewhere does nothing, and one on a path whose peer still answers its `PING` leaves
/// the path alive.
#[test]
fn unknown_index_only_starts_a_handshake() {
    let (mut p, a, b) = direct_pair();
    let now = p.now();
    let a_id = p.id(a).unwrap();
    let (_, remote) = p.core(b).unwrap().send_pair(now, &a_id).unwrap();
    let mut msg = Vec::new();
    LinkMsg::UnknownIndex(remote).encode(&mut msg);
    let inits = sent(&p, INIT).len();
    p.inject(
        "10.9.0.3:4000".parse().unwrap(),
        p.addr(b).unwrap(),
        msg.clone(),
    );
    p.run_for(Duration::from_millis(100));
    assert_eq!(sent(&p, INIT).len(), inits, "case=forged from elsewhere");
    let slots = p.core(b).unwrap().slot_count();
    p.inject(p.addr(a).unwrap(), p.addr(b).unwrap(), msg);
    p.run_for(Duration::from_millis(10));
    assert_eq!(sent(&p, INIT).len(), inits + 1, "case=one INIT");
    assert!(
        p.core(b).unwrap().slot_count() > slots,
        "case=nothing removed"
    );
    assert!(peer(&mut p, b, a).is_some());
    p.run_for(Duration::from_millis(500));
    let pb = peer(&mut p, b, a).unwrap();
    let status = p.core(b).unwrap().status(pb).unwrap();
    assert!(status.healthy(), "case=the answered path stays alive");
    p.send_quic(b, pb, QUIC);
    p.run_for(Duration::from_millis(100));
    assert_eq!(p.quic(a).len(), 1);
}

/// Both nodes `reach` each other, `b` starting `skew` later, over a pipe of `delay`; then
/// QUIC flows both ways.
fn cross(delay: Duration, skew: Duration) -> (Pipe, usize, usize) {
    let mut p = Pipe::new();
    p.set_delay(delay);
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let (a_id, b_id) = (p.id(a).unwrap(), p.id(b).unwrap());
    let (a_addr, b_addr) = (p.addr(a).unwrap(), p.addr(b).unwrap());
    p.command(
        a,
        CallId::new(1),
        LinkCall::Reach {
            node: b_id,
            addr: b_addr,
            pin: None,
        },
    );
    p.run_for(skew);
    p.command(
        b,
        CallId::new(2),
        LinkCall::Reach {
            node: a_id,
            addr: a_addr,
            pin: None,
        },
    );
    p.run_for(Duration::from_secs(1));
    for _ in 0..3 {
        let (pa, pb) = (peer(&mut p, a, b).unwrap(), peer(&mut p, b, a).unwrap());
        p.send_quic(a, pa, QUIC);
        p.send_quic(b, pb, QUIC);
        p.run_for(Duration::from_secs(3));
    }
    (p, a, b)
}

/// Both sides send on the same session: ours on one side is the remote on the other.
fn converged(p: &mut Pipe, a: usize, b: usize) -> bool {
    let now = p.now();
    let (a_id, b_id) = (p.id(a).unwrap(), p.id(b).unwrap());
    let on_a = p.core(a).unwrap().send_pair(now, &b_id);
    let on_b = p.core(b).unwrap().send_pair(now, &a_id);
    matches!((on_a, on_b), (Some((x, y)), Some((v, w))) if x == w && y == v)
}

/// Invariant 18, rule 21: crossing `INIT`s converge on one session on both sides.
#[test]
fn crossing_inits_converge_on_one_session() {
    let (mut p, a, b) = cross(Duration::from_millis(20), Duration::ZERO);
    assert!(converged(&mut p, a, b));
    assert!(p.quic(a).len() >= 3 && p.quic(b).len() >= 3);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Invariant 18 over arrival orders: any delay and start skew converge.
    #[test]
    fn crossing_inits_converge_in_any_order(delay in 1u64..60, skew in 0u64..120) {
        let (mut p, a, b) = cross(Duration::from_millis(delay), Duration::from_millis(skew));
        prop_assert!(converged(&mut p, a, b));
    }
}

/// 15-link.md › Handle: `trust` replaces the set; over the cap it keeps the old one.
#[test]
fn trust_replaces_the_trusted_set() {
    let mut p = Pipe::new();
    let a = p.add_node(1, None);
    let set: Vec<NodeId> = (10..12).map(|s| crate::harness::key(s).node_id()).collect();
    p.command(a, CallId::new(1), LinkCall::Trust(set));
    let over = vec![crate::harness::key(3).node_id(); MAX_TRUSTED + 1];
    p.command(a, CallId::new(2), LinkCall::Trust(over));
    let replies: Vec<LinkOutput> = p.outputs(a);
    let want = [
        LinkOutput::Reply {
            call: CallId::new(1),
            reply: LinkReply::Trusted(Trusted::Replaced),
        },
        LinkOutput::Reply {
            call: CallId::new(2),
            reply: LinkReply::Trusted(Trusted::Replaced),
        },
    ];
    // Duplicates collapse: 257 copies of one NodeId are one NodeId.
    assert_eq!(replies, want);
    let many: Vec<NodeId> = (0..=MAX_TRUSTED as u16)
        .map(|n| {
            let mut seed = [0x5A; 32];
            seed[..2].copy_from_slice(&n.to_be_bytes());
            lattice_key::NodeKey::from_secret(lattice_key::SecretKeyBytes::new(seed)).node_id()
        })
        .collect();
    p.command(a, CallId::new(3), LinkCall::Trust(many));
    let out = p.outputs(a);
    assert_eq!(
        out,
        [LinkOutput::Reply {
            call: CallId::new(3),
            reply: LinkReply::Trusted(Trusted::OverCap)
        }]
    );
}

/// 15-link.md › Link API: two cores driven by hand through `new`, `handle`, `poll_transmit`,
/// `poll_output`, `deadline`, `send` and `status`; QUIC comes back as a `Delivery`.
#[test]
fn the_api_drives_two_cores_by_hand() {
    let (ka, kb) = (crate::harness::key(1), crate::harness::key(2));
    let (a_id, b_id) = (ka.node_id(), kb.node_id());
    let mut cores = [
        LinkCore::new(std::sync::Arc::new(ka), None, Entropy::Seeded([1; 32])).unwrap(),
        LinkCore::new(std::sync::Arc::new(kb), None, Entropy::Seeded([2; 32])).unwrap(),
    ];
    let addrs: [SocketAddr; 2] = [
        "10.0.0.1:4000".parse().unwrap(),
        "10.0.0.2:4000".parse().unwrap(),
    ];
    let mut now = Duration::ZERO;
    let reach = LinkCall::Reach {
        node: b_id,
        addr: addrs[1],
        pin: None,
    };
    cores[0].command(now, CallId::new(1), reach);
    let mut reached = None;
    let mut delivered = Vec::new();
    for step in 0..100 {
        pump(&mut cores, &addrs, now, 1_000 + step, &mut delivered);
        while let Some(out) = cores[0].poll_output() {
            if let LinkOutput::Reply {
                reply: LinkReply::Reached(Ok(r)),
                ..
            } = out
            {
                reached = Some(r);
                let q = cores[0].send(now, r.peer(), QUIC).unwrap();
                let input = Input::Datagram {
                    from: addrs[0],
                    bytes: q.bytes(),
                };
                assert_eq!(
                    cores[1].handle(now, 1_000 + step, input),
                    None,
                    "case=CONFIRM first"
                );
            }
        }
        now += Duration::from_millis(10);
    }
    let r = reached.unwrap();
    assert_eq!(PeerAddr::of(r.peer().addr()), Some(r.peer()));
    assert!(cores[0].status(r.peer()).is_some_and(|s| s.healthy()));
    assert_eq!(delivered.len(), 1, "case=the held QUIC datagram");
    let (j, from, bytes) = &delivered[0];
    assert_eq!(
        (*j, cores[1].node_of(*from), bytes.as_slice()),
        (1, Some(a_id), QUIC)
    );
}

/// One round of the hand-driven pair: due timers, then every datagram across.
fn pump(
    cores: &mut [LinkCore; 2],
    addrs: &[SocketAddr; 2],
    now: Duration,
    wall: u64,
    delivered: &mut Vec<(usize, PeerAddr, Vec<u8>)>,
) {
    for i in 0..2 {
        if cores[i].deadline().is_some_and(|t| t <= now) {
            cores[i].handle(now, wall, Input::Timer);
        }
        while let Some(t) = cores[i].poll_transmit(now) {
            let j = 1 - i;
            let input = Input::Datagram {
                from: addrs[i],
                bytes: t.bytes(),
            };
            if let Some(d) = cores[j].handle(now, wall, input) {
                delivered.push((j, d.peer(), t.bytes()[d.range()].to_vec()));
            }
        }
    }
}

/// Rules 35, 51: a restarted initiator reaches the responder again and maps to its old
/// `PeerAddr`; a network change with young keys starts no rekey (rule 24).
#[test]
fn a_restarted_initiator_maps_to_the_same_peer() {
    let (mut p, a, b) = direct_pair();
    let before = peer(&mut p, b, a);
    let inits = sent(&p, INIT).len();
    p.feed(a, Input::NetworkChanged);
    p.run_for(Duration::from_millis(100));
    assert_eq!(sent(&p, INIT).len(), inits, "case=young keys");
    p.restart(a, 1, None);
    assert!(reach(&mut p, a, b).is_ok());
    assert_eq!(peer(&mut p, b, a), before);
}

/// Rule 7: without OS randomness there is no core; a fixed boot id would repeat across
/// starts, so an old boot's `INIT`s would pass rule 18.
#[test]
fn a_core_without_entropy_is_refused() {
    let key = std::sync::Arc::new(crate::harness::key(1));
    let core = LinkCore::new(key, None, Entropy::Os(|_| false));
    assert_eq!(core.err().map(|e| e.code()), Some("link.entropy"));
}
