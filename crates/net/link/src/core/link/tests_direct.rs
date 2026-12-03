//! `direct` off and on, on `harness::Pipe` (13-path-control.md, rule 37;
//! 16-link-handshake.md, rules 40, 43).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{INIT, Pipe, RESP, peer, reach, reach_at, sent};
use super::tests_ping::relay_pair;
use super::*;
use lattice_relay_proto::LinkRecord;
use lattice_transport::PathKind;

const SEC: Duration = Duration::from_secs(1);

/// Runs `SetDirect(direct)` on node `i`; asserts its reply and returns the other outputs.
fn set_direct(p: &mut Pipe, i: usize, direct: Direct) -> Vec<LinkOutput> {
    let call = CallId::new(902);
    p.command(i, call, LinkCall::SetDirect(direct));
    let (replies, rest): (Vec<_>, Vec<_>) = p.outputs(i).into_iter().partition(|o| {
        matches!(
            o,
            LinkOutput::Reply {
                call: c,
                reply: LinkReply::DirectSet,
            } if *c == call
        )
    });
    assert_eq!(replies.len(), 1, "SetDirect answered");
    rest
}

/// The kind of path node `i` sends on to node `j`.
fn kind(p: &mut Pipe, i: usize, j: usize) -> PathKind {
    let pj = peer(p, i, j).unwrap();
    p.core(i).unwrap().status(pj).unwrap().path().kind()
}

/// Node `i`'s direct paths to node `j`.
fn directs(p: &mut Pipe, i: usize, j: usize) -> Vec<Path> {
    let id = p.id(j).unwrap();
    let peer = p.core(i).unwrap().peers.get(&id).unwrap();
    let all = peer.paths.iter().copied();
    all.filter(|q| matches!(q, Path::Direct(_))).collect()
}

/// Flights from node `i` straight to node `j`'s address: no relay between.
fn raw(p: &Pipe, i: usize, j: usize) -> usize {
    let (from, to) = (p.addr(i).unwrap(), p.addr(j).unwrap());
    p.log()
        .iter()
        .filter(|f| f.from == from && f.to == to)
        .count()
}

/// Rule 37: off removes the direct path; the peer moves to its relay path on the same
/// session and connection, poked, and stays healthy there.
#[test]
fn direct_off_falls_back_to_the_relay_on_the_same_session() {
    let (mut p, _, a, b) = relay_pair();
    p.run_for(5 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct, "case=punched");
    let pb = peer(&mut p, a, b).unwrap();
    let out = set_direct(&mut p, a, Direct::Off);
    assert_eq!(kind(&mut p, a, b), PathKind::Relay, "case=at once");
    assert_eq!(directs(&mut p, a, b), Vec::new());
    let poked = out
        .iter()
        .any(|o| matches!(o, LinkOutput::Status { peer, poke: true, .. } if *peer == pb));
    assert!(poked, "case=poked: {out:?}");
    p.run_for(40 * SEC);
    assert_eq!(peer(&mut p, a, b), Some(pb), "case=same connection");
    let status = p.core(a).unwrap().status(pb).unwrap();
    assert!(status.healthy(), "case=healthy");
    assert_eq!(status.path().kind(), PathKind::Relay, "case=still relay");
    assert_eq!(
        directs(&mut p, a, b),
        Vec::new(),
        "case=no direct path again"
    );
}

/// Rule 37: while off, no `CANDIDATES` goes out, a received one gets no ack, and no punch
/// ping goes to the peer: both sides stay on the relay.
#[test]
fn direct_off_sends_no_candidates_and_never_punches() {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let b = p.add_node(2, Some(r));
    let a = p.add_node(1, Some(r));
    set_direct(&mut p, a, Direct::Off);
    p.run_for(SEC);
    let (relay, _) = p.relay(r).unwrap();
    let reached = reach_at(&mut p, a, b, relay, None).unwrap();
    assert_eq!(reached.kind(), PathKind::Relay);
    p.run_for(Duration::from_millis(100));
    let (pa, pb) = (peer(&mut p, b, a).unwrap(), reached.peer());
    let now = p.now();
    p.core(a).unwrap().hold(now, pb);
    p.core(b).unwrap().hold(now, pa);
    p.run_for(40 * SEC);
    let records = &p.core(a).unwrap().sealed;
    let lists = records.iter().any(|(_, r)| {
        matches!(
            r,
            LinkRecord::Candidates { .. } | LinkRecord::CandidatesAck(_)
        )
    });
    assert!(!lists, "case=no list, no ack");
    assert_eq!(raw(&p, a, b), 0, "case=nothing raw to the peer");
    assert_eq!(kind(&mut p, a, b), PathKind::Relay);
    assert_eq!(kind(&mut p, b, a), PathKind::Relay, "case=the peer too");
    assert_eq!(directs(&mut p, b, a), Vec::new());
}

/// Rule 37; 16-link-handshake.md, rule 40: a raw `INIT` to a node with direct off gets no
/// answer, even without a home relay.
#[test]
fn direct_off_drops_a_raw_init() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    set_direct(&mut p, b, Direct::Off);
    assert_eq!(reach(&mut p, a, b), Err(TransportError::Unreachable));
    assert!(!sent(&p, INIT).is_empty(), "case=the INIT went");
    assert_eq!(sent(&p, RESP), Vec::new(), "case=no RESP");
}

/// Rule 37; 16-link-handshake.md, rule 43: with direct off, a dial to a `host:port` that
/// is no relay sends the probe alone and fails `transport.unreachable` at the dial budget;
/// a direct `RESP` to an `INIT` sent before off never wins.
#[test]
fn direct_off_dials_a_non_relay_contact_unreachable() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    set_direct(&mut p, a, Direct::Off);
    let start = p.now();
    assert_eq!(reach(&mut p, a, b), Err(TransportError::Unreachable));
    assert_eq!(sent(&p, INIT), Vec::new(), "case=no direct INIT");
    assert!(raw(&p, a, b) > 0, "case=the probe went");
    assert!(p.now() - start >= dial_budget(), "case=at the budget");

    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let call = CallId::new(903);
    let node = p.id(b).unwrap();
    let addr = p.addr(b).unwrap();
    p.command(
        a,
        call,
        LinkCall::Reach {
            node,
            addr,
            pin: None,
        },
    );
    set_direct(&mut p, a, Direct::Off);
    p.run_for(15 * SEC);
    assert!(!sent(&p, RESP).is_empty(), "case=the peer answered");
    let reached = p.outputs(a).into_iter().find_map(|o| match o {
        LinkOutput::Reply {
            call: c,
            reply: LinkReply::Reached(r),
        } if c == call => Some(r),
        _ => None,
    });
    assert_eq!(
        reached,
        Some(Err(TransportError::Unreachable)),
        "case=RESP lost"
    );
    assert_eq!(peer(&mut p, a, b), None);
}

fn dial_budget() -> Duration {
    super::dial::DIAL_BUDGET
}

/// Rule 37: on again announces our candidates at once, which starts a punch round: the
/// direct path comes back.
#[test]
fn direct_on_again_punches_at_once() {
    let (mut p, _, a, b) = relay_pair();
    p.run_for(5 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Direct, "case=punched");
    set_direct(&mut p, a, Direct::Off);
    p.run_for(40 * SEC);
    assert_eq!(kind(&mut p, a, b), PathKind::Relay, "case=off");
    let lists = |p: &mut Pipe| {
        let records = &p.core(a).unwrap().sealed;
        let all = records.iter();
        all.filter(|(_, r)| matches!(r, LinkRecord::Candidates { .. }))
            .count()
    };
    let before = lists(&mut p);
    set_direct(&mut p, a, Direct::On);
    assert_eq!(lists(&mut p), before + 1, "case=announced at once");
    p.run_for(5 * SEC);
    assert!(!directs(&mut p, a, b).is_empty(), "case=punched again");
    assert_eq!(kind(&mut p, a, b), PathKind::Direct);
}

/// Rule 37: a responder session answered on a direct path before off never confirms after
/// it: the `DATA` that would confirm it makes no direct path and no peer.
#[test]
fn direct_off_drops_an_unconfirmed_direct_responder_session() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let node = p.id(b).unwrap();
    let addr = p.addr(b).unwrap();
    let call = CallId::new(904);
    p.command(
        a,
        call,
        LinkCall::Reach {
            node,
            addr,
            pin: None,
        },
    );
    // The raw `INIT` arrives and is answered; `a`'s `CONFIRM` is still on its way.
    p.run_for(Duration::from_millis(15));
    assert_eq!(sent(&p, RESP).len(), 1, "case=the RESP went");
    assert_eq!(peer(&mut p, b, a), None, "case=not confirmed yet");
    set_direct(&mut p, b, Direct::Off);
    p.run_for(SEC);
    let id = p.id(a).unwrap();
    let paths = p.core(b).unwrap().peers.get(&id).map(|q| q.paths.clone());
    assert_eq!(paths, None, "case=no peer, no direct path");
}
