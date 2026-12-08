//! The dial flow on `harness::Pipe` (16-link-handshake.md › Invariants 11, 14).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{DATA, INIT, Pipe, RESP, inner, kind, reach, reach_at, sent};
use super::*;
use crate::harness::Fate;
use lattice_relay_proto::{RelayMsg, decode};

/// Whether `bytes` is a `REGISTER` signed by a node (a probe names none).
fn signed_register(bytes: &[u8]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::Register { node_id, .. }) if node_id.as_bytes() != &[0; 32])
}

fn is_cookie(bytes: &[u8]) -> bool {
    matches!(decode(bytes), Ok(RelayMsg::Cookie { .. }))
}

/// `b` homed at relay `r`; `a` direct-only.
fn dialer_and_relayed() -> (Pipe, usize, usize, usize) {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let b = p.add_node(2, Some(r));
    let a = p.add_node(1, None);
    p.run_for(Duration::from_secs(1));
    (p, r, a, b)
}

/// Invariant 14, rules 43–44: a probe and an `INIT` in one flight; a signed `REGISTER`
/// only after the relay's `COOKIE`.
#[test]
fn no_register_before_a_cookie() {
    let (mut p, r, a, b) = dialer_and_relayed();
    let relay = p.relay(r).unwrap();
    let a_addr = p.addr(a).unwrap();
    let start = p.log().len();
    let reached = reach_at(&mut p, a, b, relay).unwrap();
    assert_eq!(reached.kind(), PathKind::Relay);
    let log = &p.log()[start..];
    let first_cookie = log
        .iter()
        .position(|f| f.to == a_addr && is_cookie(&f.bytes))
        .unwrap();
    let first_register = log
        .iter()
        .position(|f| f.from == a_addr && signed_register(&f.bytes))
        .unwrap();
    assert!(first_cookie < first_register);
    let flight: Vec<u8> = log
        .iter()
        .take_while(|f| f.from == a_addr)
        .map(|f| f.bytes[0])
        .collect();
    assert_eq!(flight, [0x01, INIT], "case=probe and INIT in one flight");
}

/// Rule 45: a valid `RESP` at `host:port` means the node answers there itself: the session
/// is direct.
#[test]
fn a_direct_answer_at_the_host_is_a_direct_session() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let addr = p.addr(b).unwrap();
    let reached = reach_at(&mut p, a, b, addr).unwrap();
    assert_eq!(reached.kind(), PathKind::Direct);
}

/// Invariant 14, rule 48: no QUIC before a session; the first QUIC goes right behind a
/// `CONFIRM`.
#[test]
fn no_quic_before_a_session() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let now = p.now();
    for n in 1..=4 {
        assert_eq!(
            p.core(a).unwrap().send(now, PeerAddr::nth(n), b"\x40quic"),
            None
        );
    }
    let reached = reach(&mut p, a, b).unwrap();
    let start = p.log().len();
    p.send_quic(a, reached.peer(), super::tests::QUIC);
    let kinds: Vec<u8> = p.log()[start..].iter().map(kind).collect();
    assert_eq!(kinds, [DATA, 0x40], "case=CONFIRM, then QUIC");
    p.run_for(Duration::from_millis(100));
    assert_eq!(
        sent(&p, DATA).len(),
        3,
        "case=at RESP, before QUIC, 50 ms later"
    );
}

/// Rule 42: a dial to our own home relay waits for its `REG_OK`, then runs through `SEND`.
#[test]
fn a_dial_at_the_home_relay_goes_through_send() {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let (a, b) = (p.add_node(1, Some(r)), p.add_node(2, Some(r)));
    let relay = p.relay(r).unwrap();
    let reached = reach_at(&mut p, a, b, relay).unwrap();
    assert_eq!(reached.kind(), PathKind::Relay);
    let now = p.now();
    p.session(a, CallId::new(5), p.id(b).unwrap());
    let out = p.outputs(a);
    assert!(out.contains(&LinkOutput::Session {
        call: CallId::new(5),
        result: Ok(reached.peer())
    }));
    let _ = now;
}

/// Invariant 11, rules 28–29: a lost `RESP` is retried from the `INIT` at 300 ms, 900 ms,
/// 2.1 s and 4.5 s with fresh ephemerals, and the dial ends at `DIAL_BUDGET`.
#[test]
fn a_lost_resp_is_retried_from_the_init_until_the_budget() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    p.set_filter(|f| {
        if kind(f) == RESP {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let start = p.now();
    assert_eq!(reach(&mut p, a, b), Err(TransportError::Unreachable));
    let inits = sent(&p, INIT);
    let at: Vec<u128> = inits.iter().map(|f| (f.at - start).as_millis()).collect();
    assert_eq!(inits.len(), 5, "case=first and 4 retries: {at:?}");
    let ephemerals: std::collections::BTreeSet<&[u8]> =
        inits.iter().map(|f| &f.bytes[5..37]).collect();
    assert_eq!(ephemerals.len(), 5);
    p.run_for(Duration::from_secs(30));
    assert_eq!(sent(&p, INIT).len(), 5, "case=nothing after the budget");
    let now = p.now();
    p.session(a, CallId::new(5), p.id(b).unwrap());
    assert_eq!(
        p.outputs(a),
        [LinkOutput::Session {
            call: CallId::new(5),
            result: Err(TransportError::Unreachable)
        }]
    );
    let _ = now;
}

/// 15-link.md, rule 19: `session` without one fails at once with `transport.unreachable`.
#[test]
fn a_session_without_a_handshake_is_unreachable() {
    let mut p = Pipe::new();
    let a = p.add_node(1, None);
    p.session(a, CallId::new(1), crate::harness::key(2).node_id());
    assert_eq!(
        p.outputs(a),
        [LinkOutput::Session {
            call: CallId::new(1),
            result: Err(TransportError::Unreachable)
        }]
    );
}

/// D65: a `COOKIE` with bytes after its fixed fields (an older relay that still appends an
/// id) answers a probe like a 33-byte one.
#[test]
fn a_cookie_with_a_tail_still_answers_the_probe() {
    let (mut p, r, a, b) = dialer_and_relayed();
    let relay = p.relay(r).unwrap();
    let a_addr = p.addr(a).unwrap();
    p.set_filter(move |f| {
        if f.to == a_addr && is_cookie(&f.bytes) {
            let mut out = f.bytes.clone();
            out.extend_from_slice(&[0xEE; 32]);
            Fate::Rewrite(out)
        } else {
            Fate::Deliver
        }
    });
    let reached = reach_at(&mut p, a, b, relay).unwrap();
    assert_eq!(reached.kind(), PathKind::Relay);
}

/// Rule 43: a relay answers a probe with a 33-byte `COOKIE` that names no id.
#[test]
fn the_relay_cookie_is_33_bytes() {
    let (mut p, r, a, b) = dialer_and_relayed();
    let relay = p.relay(r).unwrap();
    let a_addr = p.addr(a).unwrap();
    reach_at(&mut p, a, b, relay).unwrap();
    let cookie = p
        .log()
        .iter()
        .find(|f| f.to == a_addr && is_cookie(&f.bytes))
        .unwrap();
    assert_eq!(cookie.bytes.len(), 33);
}

/// Rule 43: a `COOKIE` counts only from the probed `host:port`; one from another source
/// starts no signed `REGISTER`.
#[test]
fn a_cookie_from_another_address_is_dropped() {
    let mut p = Pipe::new();
    let (r, s) = (p.add_relay(50), p.add_relay(51));
    let b = p.add_node(2, Some(r));
    let a = p.add_node(1, None);
    p.run_for(Duration::from_secs(1));
    let (relay, other) = (p.relay(r).unwrap(), p.relay(s).unwrap());
    let a_addr = p.addr(a).unwrap();
    p.set_filter(move |f| {
        if f.to == a_addr && is_cookie(&f.bytes) {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let node = p.id(b).unwrap();
    p.command(a, CallId::new(1), LinkCall::Reach { node, addr: relay });
    p.run_for(Duration::from_millis(50));
    let cookie = p
        .log()
        .iter()
        .find(|f| f.to == a_addr && is_cookie(&f.bytes))
        .unwrap();
    let bytes = cookie.bytes.clone();
    let start = p.log().len();
    p.feed(
        a,
        Input::Datagram {
            from: other,
            bytes: &bytes,
        },
    );
    p.run_for(Duration::from_millis(50));
    let registers = p.log()[start..]
        .iter()
        .filter(|f| f.from == a_addr && signed_register(&f.bytes))
        .count();
    assert_eq!(registers, 0, "case=a COOKIE from elsewhere");
}

/// Rule 20: QUIC held behind a `CONFIRM` waits in a small queue, so two new sessions'
/// first datagrams sent before the next `poll_transmit` both go out.
#[test]
fn two_held_quic_datagrams_both_go_out() {
    let mut p = Pipe::new();
    let (a, b, c) = (
        p.add_node(1, None),
        p.add_node(2, None),
        p.add_node(3, None),
    );
    let (to_b, to_c) = (reach(&mut p, a, b).unwrap(), reach(&mut p, a, c).unwrap());
    let now = p.now();
    let core = p.core(a).unwrap();
    for to in [to_b.peer(), to_c.peer()] {
        let confirm = core.send(now, to, &[0x40; 40]).unwrap();
        assert_eq!(
            inner(confirm.bytes()).first(),
            Some(&DATA),
            "case=CONFIRM first"
        );
    }
    let mut sent = Vec::new();
    while let Some(t) = core.poll_transmit(now) {
        sent.push(t.to());
    }
    for (i, node) in [(b, "b"), (c, "c")] {
        let addr = p.addr(i).unwrap();
        assert!(sent.contains(&addr), "case=held QUIC to {node}: {sent:?}");
    }
}
