//! The deck's controls on `harness::Pipe`: the home relay to `none` and back, live
//! (15-link.md › Handle; specs/10-settings.md, rule 29a; specs/02-connectivity.md,
//! rule 20a).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::tests::{Pipe, peer};
use super::tests_ping::relay_pair;
use super::*;
use crate::core::relay::Registration;

const SEC: Duration = Duration::from_secs(1);

/// Runs `SetHome(relay)` on node `i`; asserts its reply.
pub(super) fn set_home(p: &mut Pipe, i: usize, relay: Option<HomeRelay>) {
    let call = CallId::new(900);
    p.command(i, call, LinkCall::SetHome(relay));
    let replied = p.outputs(i).into_iter().any(|o| {
        matches!(
            o,
            LinkOutput::Reply {
                call: c,
                reply: LinkReply::HomeSet,
            } if c == call
        )
    });
    assert!(replied, "SetHome answered");
}

/// Datagrams node `i` sent to `to` so far.
fn sent_to(p: &Pipe, i: usize, to: SocketAddr) -> usize {
    let from = p.addr(i).unwrap();
    p.log()
        .iter()
        .filter(|f| f.from == from && f.to == to)
        .count()
}

/// specs/10-settings.md, rule 29a: a change to `none` ends the home registration: no
/// status, no `KEEPALIVE`, no `REGISTER` there any more.
#[test]
fn a_cleared_home_ends_its_registration() {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let a = p.add_node(1, Some(r));
    p.run_for(SEC);
    let (relay, _) = p.relay(r).unwrap();
    assert!(p.core(a).unwrap().relay_statuses()[0].is_home());
    set_home(&mut p, a, None);
    assert_eq!(p.core(a).unwrap().relay_statuses(), Vec::new());
    let before = sent_to(&p, a, relay);
    p.run_for(90 * SEC);
    assert_eq!(sent_to(&p, a, relay), before, "nothing to the old home");
}

/// 15-link.md › Handle: a cleared home registration a peer path still uses stays as an
/// extra, so the link on it does not stall.
#[test]
fn a_cleared_home_used_by_a_peer_stays_an_extra() {
    let (mut p, r, a, b) = relay_pair();
    p.run_for(3 * SEC);
    set_home(&mut p, a, None);
    let (relay, _) = p.relay(r).unwrap();
    let all = p.core(a).unwrap().relay_statuses();
    assert_eq!(all.len(), 1, "case=kept: {all:?}");
    assert_eq!(all[0].relay(), relay);
    assert!(!all[0].is_home(), "an extra now");
    assert!(matches!(
        all[0].registration(),
        Registration::Registered { .. }
    ));
    p.run_for(60 * SEC);
    let pb = peer(&mut p, a, b).unwrap();
    let status = p.core(a).unwrap().status(pb).unwrap();
    assert!(status.healthy(), "case=no stall");
    let kept = p.core(a).unwrap().relay_statuses();
    assert_eq!(kept.len(), 1, "case=still kept while the path is: {kept:?}");
}

/// specs/10-settings.md, rule 29a: `none` to a relay, live: a node bound without a relay
/// registers at once and shows it as its home.
#[test]
fn a_direct_only_node_can_set_a_home_later() {
    let mut p = Pipe::new();
    let r = p.add_relay(50);
    let a = p.add_node(1, None);
    p.run_for(SEC);
    assert_eq!(p.core(a).unwrap().relay_statuses(), Vec::new());
    let (relay, id) = p.relay(r).unwrap();
    set_home(&mut p, a, Some(HomeRelay::new(relay, id)));
    let all = p.core(a).unwrap().relay_statuses();
    assert!(all[0].is_home() && all[0].relay() == relay, "{all:?}");
    p.run_for(SEC);
    let all = p.core(a).unwrap().relay_statuses();
    assert!(matches!(
        all[0].registration(),
        Registration::Registered { .. }
    ));
}

/// specs/02-connectivity.md, rules 25–26: the home status shows the RTT of a `KEEPALIVE`
/// and its `PONG`, and that `PONG` moves `last_ack` and is published.
#[test]
fn a_keepalive_pong_gives_the_relay_rtt() {
    let mut p = Pipe::new();
    p.add_relay(50);
    let a = p.add_node(1, Some(0));
    p.run_for(SEC);
    let first = p.core(a).unwrap().relay_statuses()[0];
    assert!(first.last_ack().is_some(), "the REG_OK is an answer");
    assert_eq!(first.rtt(), None, "no KEEPALIVE yet");
    p.outputs(a);
    p.run_for(26 * SEC);
    let now = p.core(a).unwrap().relay_statuses()[0];
    assert_eq!(
        now.rtt(),
        Some(Duration::from_millis(20)),
        "the pipe's round trip"
    );
    assert!(now.last_ack() > first.last_ack());
    let shown = p
        .outputs(a)
        .into_iter()
        .any(|o| matches!(o, LinkOutput::Relays(all) if all[0].last_ack() == now.last_ack()));
    assert!(shown, "the new answer is published");
}

/// 15-link.md › Handle: each `PONG` moves `last_ack`, keepalive after keepalive.
#[test]
fn each_pong_moves_last_ack() {
    let mut p = Pipe::new();
    p.add_relay(50);
    let a = p.add_node(1, Some(0));
    let mut acks = Vec::new();
    for _ in 0..4 {
        p.run_for(25 * SEC);
        acks.push(p.core(a).unwrap().relay_statuses()[0].last_ack());
    }
    assert!(acks[0].is_some(), "{acks:?}");
    assert!(acks.windows(2).all(|w| w[0] < w[1]), "{acks:?}");
}
