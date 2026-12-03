//! Replay guards, peer paths and key life at their edges, with a hand-driven initiator
//! (16-link-handshake.md, rules 18, 25, 33–34, 37, 39).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::noise::{self, Hello};
use super::session::{Born, Session};
use super::tests::{Pipe, RESP, kind, sent};
use super::*;
use lattice_key::NodeKey;

/// An `INIT` sent by hand, and the handshake that sent it.
struct Hand {
    key: NodeKey,
    hs: noise::HandshakeState,
    init: Vec<u8>,
    from: SocketAddr,
    sender: SessionIndex,
}

/// The `INIT` number `counter` of key `seed` (boot 99) to `to`, sent from `from`.
fn hand(seed: u8, counter: u32, to: &NodeId, from: SocketAddr) -> Hand {
    let key = crate::harness::key(seed);
    let responder = to.x25519_public().unwrap();
    let hello = Hello::new(key.node_id(), 99, counter);
    let sender = SessionIndex::from_bytes([seed, 0, 0, counter as u8]);
    let draw = Draw::new(Entropy::Seeded([counter as u8; 32]));
    let secret = key.x25519_secret();
    let (hs, parts) =
        noise::start_init(draw, secret.as_bytes(), &responder, &hello, sender).unwrap();
    let mut init = Vec::new();
    LinkMsg::Init(noise::finish_init(&parts, [0; 8], &responder, None)).encode(&mut init);
    Hand {
        key,
        hs,
        init,
        from,
        sender,
    }
}

/// The `CONFIRM` that answers the responder's `RESP` to `hand`, from `responder`.
fn confirm(p: &Pipe, hand: Hand, responder: NodeId) -> Vec<u8> {
    let resp = p
        .log()
        .iter()
        .filter(|f| f.to == hand.from && kind(f) == RESP)
        .find_map(|f| match LinkMsg::decode(&f.bytes) {
            Some(LinkMsg::Resp(r)) if r.receiver() == hand.sender => Some(r),
            _ => None,
        })
        .unwrap();
    let keys = noise::read_resp(hand.hs, &resp).unwrap();
    let own = hand.key.node_id().x25519_public().unwrap();
    let path = Path::direct(hand.from);
    let source = Origin::direct(hand.from).source();
    let born = Born::initiator(responder, resp.sender(), keys, own, path, source);
    let mut session = Session::new(born, p.now(), 0);
    session.confirm_before_quic(p.now()).unwrap()
}

/// Rule 18: sessions that confirm out of order never lower the stored counter, so a
/// replay of the higher `INIT` still opens nothing.
#[test]
fn an_out_of_order_confirmation_keeps_the_replay_guard() {
    let mut p = Pipe::new();
    let b = p.add_node(2, None);
    let (b_id, b_addr) = (p.id(b).unwrap(), p.addr(b).unwrap());
    let from: SocketAddr = "10.0.0.1:4000".parse().unwrap();
    let (six, five) = (hand(1, 6, &b_id, from), hand(1, 5, &b_id, from));
    let replay = six.init.clone();
    p.inject(from, b_addr, six.init.clone());
    p.inject(from, b_addr, five.init.clone());
    p.run_for(Duration::from_millis(50));
    let (c6, c5) = (confirm(&p, six, b_id), confirm(&p, five, b_id));
    p.inject(from, b_addr, c6);
    p.run_for(Duration::from_millis(50));
    p.inject(from, b_addr, c5);
    p.run_for(Duration::from_millis(50));
    assert!(
        p.core(b)
            .unwrap()
            .peer_of(&crate::harness::key(1).node_id())
            .is_some()
    );
    let resps = sent(&p, RESP).len();
    p.inject(from, b_addr, replay);
    p.run_for(Duration::from_millis(50));
    assert_eq!(sent(&p, RESP).len(), resps, "case=the replay of counter 6");
}

/// Rules 37, 39: a direct address belongs to the peer that handshook from it last; a stale
/// peer that used it before loses it, so QUIC from it reaches the new peer.
#[test]
fn a_shared_direct_address_belongs_to_its_newest_peer() {
    let x: SocketAddr = "10.0.0.50:4000".parse().unwrap();
    let id = |s: u8| crate::harness::key(s).node_id();
    // The stale peer sorts first, as a scan in NodeId order would find it.
    let (stale, fresh) = if id(1) < id(3) { (1, 3) } else { (3, 1) };
    let mut p = Pipe::new();
    let b = p.add_node(2, None);
    let i = p.add_node_at(stale, None, x);
    assert!(super::tests::reach(&mut p, i, b).is_ok());
    p.restart(i, fresh, None);
    assert!(super::tests::reach(&mut p, i, b).is_ok());
    p.run_for(Duration::from_millis(100));
    let new_peer = p.core(b).unwrap().peer_of(&id(fresh)).unwrap();
    assert!(p.core(b).unwrap().peer_of(&id(stale)).is_some());
    p.quic(b);
    p.inject(x, p.addr(b).unwrap(), super::tests::QUIC.to_vec());
    p.run_for(Duration::from_millis(50));
    let to: Vec<PeerAddr> = p.quic(b).into_iter().map(|(peer, _)| peer).collect();
    assert_eq!(to, vec![new_peer]);
}
