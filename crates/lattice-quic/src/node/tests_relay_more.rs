//! More harness tests through an in-process `RelayEngine`: relay restart, replay, inbound
//! tracking, status order (12-node.md, rules 10, 19; 01-transport.md, Paths rule 10).

use super::harness::Harness;
use super::tests::{A, B, read, streams, write};
use super::tests_relay::{kind, relay_connected};
use super::{Cmd, Input, Value};
use lattice_relay_proto::MsgKind;
use std::time::Duration;

/// S8 end to end: the relay restarts and forgets every token. Lost stall probes re-register
/// both nodes, and the same connection carries the input.
#[test]
fn a_relay_restart_recovers_on_the_same_connection() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.relays[0].restart();
    assert_eq!(write(&mut h, A, sa, b"typed"), Some(Value::Done(Ok(()))));
    let start = h.now;
    let read_id = h.cmd(
        B,
        Cmd::Read {
            conn: b.key,
            stream: sb.id,
            max: 64,
        },
    );
    let got = h.wait(B, read_id, Duration::from_secs(15));
    assert_eq!(got, Some(Value::Read(Ok(Some(b"typed".to_vec().into())))));
    assert!(
        h.now - start < Duration::from_secs(11),
        "S8: at most 10.2 s, took {:?}",
        h.now - start
    );
}

/// 01-transport.md, Paths rule 10; D3: a captured relay packet replayed raw from another
/// address reaches no connection, so it never moves one off its virtual address.
#[test]
fn a_raw_replay_from_another_address_never_moves_a_relay_connection() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    let remote = |h: &Harness| {
        let c = h.peers[B].node.conns.get(&b.key).expect("live");
        c.quinn.as_ref().map(|(_, q)| q.remote_address())
    };
    let before = remote(&h);
    // The attacker holds A's next packet back and sends its QUIC bytes raw first.
    h.drop_from = Some(A);
    let mark = h.sent[A].len();
    let w = h.cmd(
        A,
        Cmd::Write {
            conn: a.key,
            stream: sa.id,
            bytes: b"x".to_vec().into(),
        },
    );
    h.drop_from = None;
    let (_, wrapped) = h.sent[A][mark..]
        .iter()
        .find(|(_, b)| b.first() == kind(MsgKind::Send).as_ref())
        .expect("a SEND")
        .clone();
    let quic = &wrapped[lattice_relay_proto::SEND_HEADER_LEN..];
    let attacker: std::net::SocketAddr = "10.0.0.66:6666".parse().expect("addr");
    h.input(
        B,
        Input::Datagram {
            from: attacker,
            bytes: quic.into(),
        },
    );
    assert_eq!(remote(&h), before, "still the virtual address");
    let to_attacker = h.sent[B].iter().filter(|(to, _)| *to == attacker).count();
    assert_eq!(to_attacker, 0, "nothing goes to the replay's source");
    h.run_for(Duration::from_millis(500));
    assert_eq!(remote(&h), before);
    h.take(A, w);
    assert_eq!(write(&mut h, B, sb, b"ok"), Some(Value::Done(Ok(()))));
    assert_eq!(
        read(&mut h, A, sa, 2),
        Ok(b"ok".to_vec()),
        "the connection still works"
    );
}

/// The accepting side tracks its peer once the inbound connection is up, so its stalls
/// are seen too (10-netcore.md, rule 10).
#[test]
fn an_accepted_relay_connection_is_tracked() {
    let mut h = Harness::with_relay(0);
    let (a, b) = relay_connected(&mut h);
    streams(&mut h, a.key, b.key);
    let peer = h.peers[A].id;
    assert_eq!(
        h.peers[B].node.netcore.peer_state(peer),
        Some((true, false))
    );
}

/// 12-node.md, rule 19: `HomeRelayHandle::set` returns after the statuses show the new
/// home relay: `Node` publishes them before its reply.
#[test]
fn a_home_change_publishes_the_statuses_before_its_reply() {
    let mut h = Harness::with_relay(1);
    h.run_for(Duration::from_millis(100));
    let mark = h.trace.len();
    let relay = h.relays[1].home();
    h.cmd(A, Cmd::SetHome { relay });
    let outs: Vec<&str> = h.trace[mark..]
        .iter()
        .filter(|(_, side, _)| *side == A)
        .map(|(_, _, out)| out.as_str())
        .collect();
    let relays = outs.iter().position(|o| o.starts_with("Relays"));
    let reply = outs.iter().position(|o| o.starts_with("Reply"));
    assert!(relays.is_some() && relays < reply, "outputs: {outs:?}");
    assert!(
        outs[relays.unwrap_or(0)].contains("10.0.9.1"),
        "the new home first"
    );
}
