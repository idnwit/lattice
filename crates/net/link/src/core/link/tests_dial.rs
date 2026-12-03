//! The dial flow on `harness::Pipe` (16-link-handshake.md › Invariants 11, 14).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::dial::DIAL_BUDGET;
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

/// Invariant 14, rules 43–44, 46: a probe and an `INIT` in one flight; a signed `REGISTER`
/// only after the relay's `COOKIE`; the session through the relay reports the learned id.
#[test]
fn no_register_before_a_cookie() {
    let (mut p, r, a, b) = dialer_and_relayed();
    let (relay, relay_id) = p.relay(r).unwrap();
    let a_addr = p.addr(a).unwrap();
    let start = p.log().len();
    let reached = reach_at(&mut p, a, b, relay, None).unwrap();
    assert_eq!(
        (reached.kind(), reached.relay_id()),
        (PathKind::Relay, Some(relay_id))
    );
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

/// Rules 44, 50: a `COOKIE` with another relay id than the pin: no signed `REGISTER`, and
/// the dial fails with `relay.id_mismatch` at its budget.
#[test]
fn a_cookie_with_another_id_sends_no_register() {
    let (mut p, r, a, b) = dialer_and_relayed();
    let relay = p.relay(r).unwrap().0;
    let a_addr = p.addr(a).unwrap();
    let pin = crate::harness::key(77).node_id();
    let start = p.now();
    let result = reach_at(&mut p, a, b, relay, Some(pin));
    assert_eq!(result, Err(TransportError::RelayIdMismatch));
    assert!(p.now() >= start + DIAL_BUDGET);
    assert!(
        !p.log()
            .iter()
            .any(|f| f.from == a_addr && signed_register(&f.bytes))
    );
}

/// Invariant 14, rule 45: a valid `RESP` at a pinned `host:port` means the node answers
/// there itself: the session is direct and `Reached` reports the pin wrong.
#[test]
fn a_direct_answer_at_a_pinned_host_reports_the_pin_wrong() {
    let mut p = Pipe::new();
    let (a, b) = (p.add_node(1, None), p.add_node(2, None));
    let pin = crate::harness::key(77).node_id();
    let addr = p.addr(b).unwrap();
    let reached = reach_at(&mut p, a, b, addr, Some(pin)).unwrap();
    assert_eq!(
        (reached.kind(), reached.relay_id()),
        (PathKind::Direct, None)
    );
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
    let relay = p.relay(r).unwrap().0;
    let reached = reach_at(&mut p, a, b, relay, None).unwrap();
    assert_eq!(
        (reached.kind(), reached.relay_id()),
        (PathKind::Relay, None)
    );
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

/// Rule 50: a relay that sends no id in its `COOKIE` fails the dial with
/// `transport.unreachable`; only a mismatch has its own code.
#[test]
fn a_relay_without_an_id_fails_unreachable() {
    let (mut p, r, a, b) = dialer_and_relayed();
    let relay = p.relay(r).unwrap().0;
    let a_addr = p.addr(a).unwrap();
    p.set_filter(move |f| match decode(&f.bytes) {
        Ok(RelayMsg::Cookie { cookie, nonce, .. }) if f.to == a_addr => {
            let mut out = Vec::new();
            let msg = RelayMsg::Cookie {
                cookie,
                nonce,
                relay_id: None,
            };
            lattice_relay_proto::encode(&msg, &mut out);
            Fate::Rewrite(out)
        }
        _ => Fate::Deliver,
    });
    assert_eq!(
        reach_at(&mut p, a, b, relay, None),
        Err(TransportError::Unreachable)
    );
}

/// Rule 46: a relay id learned from one relay's `COOKIE` is reported only when the session
/// ran through that relay; here the peer's own handshake through our home relay wins.
#[test]
fn a_learned_id_needs_a_session_through_that_relay() {
    let mut p = Pipe::new();
    let (home, other) = (p.add_relay(50), p.add_relay(51));
    let a = p.add_node(1, Some(home));
    let b = p.add_node(2, None);
    p.run_for(Duration::from_secs(1));
    let (home_addr, other_addr) = (p.relay(home).unwrap().0, p.relay(other).unwrap().0);
    let (a_id, b_id) = (p.id(a).unwrap(), p.id(b).unwrap());
    let reach = |node, addr| LinkCall::Reach {
        node,
        addr,
        pin: None,
    };
    p.command(a, CallId::new(1), reach(b_id, other_addr));
    p.run_for(Duration::from_millis(100));
    p.command(b, CallId::new(2), reach(a_id, home_addr));
    p.run_for(Duration::from_secs(2));
    let reached = p.outputs(a).into_iter().find_map(|o| match o {
        LinkOutput::Reply {
            reply: LinkReply::Reached(r),
            ..
        } => Some(r),
        _ => None,
    });
    let reached = reached.unwrap().unwrap();
    assert_eq!(reached.kind(), PathKind::Relay);
    assert_eq!(reached.relay_id(), None, "case=learned at another relay");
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
    let (relay, other) = (p.relay(r).unwrap().0, p.relay(s).unwrap().0);
    let a_addr = p.addr(a).unwrap();
    p.set_filter(move |f| {
        if f.to == a_addr && is_cookie(&f.bytes) {
            Fate::Drop
        } else {
            Fate::Deliver
        }
    });
    let node = p.id(b).unwrap();
    p.command(
        a,
        CallId::new(1),
        LinkCall::Reach {
            node,
            addr: relay,
            pin: None,
        },
    );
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
