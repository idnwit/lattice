//! Peer pings as session records, health, pokes and relay statuses on `harness::Pipe`
//! (13-path-control.md, rules 7–19; 16-link-handshake.md, rules 27, 36).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{DATA, Pipe, direct_pair, inner, peer, reach};
use super::*;
use crate::core::relay::Registration;
use crate::harness::{Fate, Flight};
use lattice_relay_proto::{RelayMsg, decode};

/// `DATA` flights from node `i` so far.
fn data_from(p: &Pipe, i: usize) -> usize {
    let from = p.addr(i).unwrap();
    p.log()
        .iter()
        .filter(|f| f.from == from && inner(&f.bytes).first() == Some(&DATA))
        .count()
}

/// The `Status` outputs of node `i` so far.
pub(super) fn statuses(p: &mut Pipe, i: usize) -> Vec<(LinkStatus, bool)> {
    p.outputs(i)
        .into_iter()
        .filter_map(|o| match o {
            LinkOutput::Status { status, poke, .. } => Some((status, poke)),
            _ => None,
        })
        .collect()
}

fn is_data(f: &Flight) -> bool {
    inner(&f.bytes).first() == Some(&DATA)
}

/// Rules 7–9, 16: a held peer is pinged every `TICK`; its RTT is the pipe's round trip.
#[test]
fn a_held_peer_learns_its_rtt_from_pings() {
    let (mut p, a, b) = direct_pair();
    let before = data_from(&p, a);
    p.run_for(Duration::from_secs(5));
    let pings = data_from(&p, a) - before;
    // A `PING` per tick and a `PONG` per `b`'s `PING`.
    assert!((8..=12).contains(&pings), "case=pings and pongs: {pings}");
    let pa = peer(&mut p, a, b).unwrap();
    let status = p.core(a).unwrap().status(pa).unwrap();
    assert!(status.healthy());
    assert_eq!(status.path().rtt(), Duration::from_millis(20));
}

/// Rule 36: an unheld peer gets no ping.
#[test]
fn an_unheld_peer_gets_no_ping() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    reach(&mut p, a, b).unwrap();
    p.run_for(Duration::from_secs(10));
    let before = data_from(&p, a) + data_from(&p, b);
    p.run_for(Duration::from_secs(30));
    assert_eq!(data_from(&p, a) + data_from(&p, b), before);
}

/// Rules 10, 14, 15: two missed pings make the peer unhealthy; the first `PONG` after it
/// pokes, with the RTT back.
#[test]
fn a_dead_peer_turns_unhealthy_and_its_first_pong_pokes() {
    let (mut p, a, _) = direct_pair();
    p.run_for(Duration::from_secs(3));
    statuses(&mut p, a);
    p.set_filter(|f| {
        if is_data(f) {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    p.run_for(Duration::from_secs(4));
    let down = statuses(&mut p, a);
    assert!(
        down.iter().any(|(s, poke)| !s.healthy() && !poke),
        "case=unhealthy: {down:?}"
    );
    p.clear_filter();
    p.run_for(Duration::from_secs(2));
    let up = statuses(&mut p, a);
    let first = up.iter().find(|(s, _)| s.healthy()).unwrap();
    assert!(first.1, "case=the first pong pokes");
    assert_eq!(first.0.path().rtt(), Duration::from_millis(20));
}

/// `b` homed at relay `r`, `a` reached it through the relay; both hold the peer.
pub(super) fn relay_pair() -> (Pipe, usize, usize, usize) {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let b = p.add_node(2, Some(r));
    let a = p.add_node(1, Some(r));
    p.run_for(Duration::from_secs(1));
    let (relay, _) = p.relay(r).unwrap();
    let reached = super::tests::reach_at(&mut p, a, b, relay, None).unwrap();
    p.run_for(Duration::from_millis(100));
    let pb = peer(&mut p, b, a).unwrap();
    let now = p.now();
    p.core(a).unwrap().hold(now, reached.peer());
    p.core(b).unwrap().hold(now, pb);
    (p, r, a, b)
}

/// `REGISTER`s from node `i` so far.
pub(super) fn registers(p: &Pipe, i: usize) -> usize {
    let from = p.addr(i).unwrap();
    p.log()
        .iter()
        .filter(|f| f.from == from && matches!(decode(&f.bytes), Ok(RelayMsg::Register { .. })))
        .count()
}

/// Rules 17, 19: a dead relay path makes its registration suspect at once; its `REG_OK`
/// pings and pokes the peers routed through it.
#[test]
fn a_dead_relay_path_reregisters_and_its_reg_ok_pokes() {
    let (mut p, _, a, b) = relay_pair();
    p.run_for(Duration::from_secs(3));
    statuses(&mut p, a);
    let before = registers(&p, a);
    let b_addr = p.addr(b).unwrap();
    // `b` is gone for a while: the relay forwards nothing to it.
    p.set_filter(move |f| {
        if f.to == b_addr {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    p.run_for(Duration::from_secs(4));
    assert!(registers(&p, a) > before, "case=suspect: REGISTER again");
    p.clear_filter();
    p.feed(a, Input::NetworkChanged);
    p.run_for(Duration::from_secs(3));
    let up = statuses(&mut p, a);
    assert!(
        up.iter().any(|(s, poke)| s.healthy() && *poke),
        "case=poked: {up:?}"
    );
}

/// Relay status: the home relay's registration shows in `Relays`, and `SetHome` answers
/// after the statuses show the new relay.
#[test]
fn a_home_change_publishes_the_statuses_before_its_reply() {
    let mut p = Pipe::new();
    let (r, s) = (p.add_relay(50), p.add_relay(51));
    let a = p.add_node(1, Some(r));
    p.run_for(Duration::from_secs(1));
    let shown = p.outputs(a).into_iter().find_map(|o| match o {
        LinkOutput::Relays(all) => Some(all),
        _ => None,
    });
    let registered = shown.unwrap();
    assert!(matches!(
        registered[0].registration(),
        Registration::Registered { .. }
    ));
    let (to, id) = p.relay(s).unwrap();
    p.command(
        a,
        CallId::new(7),
        LinkCall::SetHome(Some(HomeRelay::new(to, id))),
    );
    let outs = p.outputs(a);
    let relays = outs
        .iter()
        .position(|o| matches!(o, LinkOutput::Relays(all) if all[0].relay() == to))
        .unwrap();
    let reply = outs
        .iter()
        .position(|o| {
            matches!(
                o,
                LinkOutput::Reply {
                    reply: LinkReply::HomeSet,
                    ..
                }
            )
        })
        .unwrap();
    assert!(relays < reply);
    assert_eq!(p.core(a).unwrap().relay_statuses().len(), 1);
    p.run_for(Duration::from_secs(1));
    let now = p.core(a).unwrap().relay_statuses();
    assert!(matches!(
        now[0].registration(),
        Registration::Registered { .. }
    ));
}

/// 16-link-handshake.md, rule 33: a peer stays held until its last connection releases it.
#[test]
fn a_peer_is_held_until_its_last_release() {
    let (mut p, _, a, b) = relay_pair();
    let (now, pb) = (p.now(), peer(&mut p, a, b).unwrap());
    let core = p.core(a).unwrap();
    assert!(core.holds(pb), "case=held");
    core.hold(now, pb);
    core.release(now, pb);
    assert!(core.holds(pb), "case=one connection left");
    core.release(now, pb);
    assert!(!core.holds(pb), "case=released");
}
