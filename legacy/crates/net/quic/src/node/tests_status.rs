//! Harness tests of each connection's status: health, end, idle timeout (12-node.md,
//! rule 12, invariants 16–18).

use super::harness::Harness;
use super::tests::{A, B, connected, read, streams, write};
use super::tests_relay::relay_connected;
use super::{Cmd, ConnKey, Input, Signal, Value};
use lattice_transport::{CloseReason, LinkStatus, TransportError};
use std::time::Duration;

/// `SURVIVE_OUTAGE`, the QUIC idle timeout (10-netcore.md › Timers; specs/core/01-connectivity.md, FR5).
const SURVIVE_OUTAGE: Duration = Duration::from_secs(120);

/// The link status side `i` last published for `conn`, else the one its connection
/// started with; `None` for an unknown connection.
fn link(h: &Harness, i: usize, conn: ConnKey) -> Option<LinkStatus> {
    let shown = h.peers[i].shown.get(&conn).map(|s| s.link);
    shown.or_else(|| h.peers[i].node.conns.get(&conn).map(|c| c.link()))
}

fn healthy(h: &Harness, i: usize, conn: ConnKey) -> Option<bool> {
    link(h, i, conn).map(|s| s.healthy())
}

fn ended(h: &Harness, i: usize, conn: ConnKey) -> Option<TransportError> {
    h.peers[i].shown.get(&conn).and_then(|s| s.ended.clone())
}

/// Path RTT through the relay in the harness: 4 hops of 10 ms.
const RELAY_RTT: Duration = Duration::from_millis(40);

/// The RTT side `i` last published for `conn`.
fn rtt(h: &Harness, i: usize, conn: ConnKey) -> Option<Duration> {
    link(h, i, conn).map(|s| s.path().rtt())
}

/// Invariant 16 (13-path-control.md, invariants 1 and 2): the deck's network drops with
/// input outstanding: within 3 s its connection turns unhealthy; after the network returns
/// it turns healthy again on the same connection, with the RTT, and delivers the input.
#[test]
fn a_stall_publishes_unhealthy_then_healthy() {
    let mut h = Harness::relay_only();
    let (a, b) = relay_connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    h.run_for(Duration::from_secs(2));
    assert_eq!(healthy(&h, A, a.key), Some(true), "healthy once up");
    assert_eq!(rtt(&h, A, a.key), Some(RELAY_RTT), "the RTT from pings");
    h.drop_from = Some(A);
    h.drop_to = Some(A);
    assert_eq!(write(&mut h, A, sa, b"typed"), Some(Value::Done(Ok(()))));
    let start = h.now;
    while healthy(&h, A, a.key) != Some(false) {
        assert!(
            h.now - start <= Duration::from_secs(3),
            "no stall by {:?}",
            h.now
        );
        h.run_for(Duration::from_millis(10));
    }
    h.run_for(Duration::from_secs(5));
    assert_eq!(
        ended(&h, A, a.key),
        None,
        "a stall never ends the connection"
    );
    h.drop_from = None;
    h.drop_to = None;
    h.input(A, Input::NetworkChanged);
    h.run_for(Duration::from_secs(1));
    assert_eq!(healthy(&h, A, a.key), Some(true), "healthy on recovery");
    assert_eq!(rtt(&h, A, a.key), Some(RELAY_RTT), "with the RTT");
    assert_eq!(read(&mut h, B, sb, 5), Ok(b"typed".to_vec()));
}

/// 10-netcore.md › Contract: a direct connection is a path too; its RTT comes from pings
/// (2 hops of 10 ms).
#[test]
fn a_direct_connection_shows_the_ping_rtt() {
    let mut h = Harness::new();
    let (a, _) = connected(&mut h);
    h.run_for(Duration::from_secs(2));
    assert_eq!(healthy(&h, A, a.key), Some(true));
    assert_eq!(rtt(&h, A, a.key), Some(Duration::from_millis(20)));
}

/// Invariant 17: a refused close reaches the peer's status as its end in the step that
/// ends the connection, and no later value takes it back.
#[test]
fn a_closed_connection_publishes_its_end() {
    let mut h = Harness::new();
    let (a, b) = connected(&mut h);
    streams(&mut h, a.key, b.key);
    assert_eq!(healthy(&h, A, a.key), Some(true), "direct stays healthy");
    let waiting = h.cmd(A, Cmd::AcceptBi { conn: a.key });
    let mark = h.trace.len();
    let reason = CloseReason::Refused;
    h.input(
        B,
        Input::Signal(Signal::Close {
            conn: b.key,
            reason,
        }),
    );
    h.run_for(Duration::from_secs(5));
    assert_eq!(ended(&h, A, a.key), Some(TransportError::Refused));
    assert_eq!(ended(&h, B, b.key), Some(TransportError::Closed));
    let failed = Some(Value::Stream(Err(TransportError::Refused)));
    assert_eq!(h.take(A, waiting), failed);
    let key = format!("{:?}", a.key);
    let outs: Vec<&(Duration, usize, String)> = h.trace[mark..]
        .iter()
        .filter(|(_, side, _)| *side == A)
        .collect();
    let at = |want: &str| outs.iter().find(|(_, _, o)| o.contains(want)).map(|t| t.0);
    let lost_at = at("Stream(Err(Refused))").expect("the waiting accept fails");
    assert_eq!(
        at("ended: Some"),
        Some(lost_at),
        "published in the same step"
    );
    let publishes: Vec<bool> = outs
        .iter()
        .filter(|(_, _, out)| out.starts_with("Publish") && out.contains(&key))
        .map(|(_, _, out)| out.contains("ended: Some"))
        .collect();
    let first = publishes
        .iter()
        .position(|e| *e)
        .expect("the end is published");
    assert!(publishes[first..].iter().all(|e| *e), "kept: {publishes:?}");
}

/// Invariant 18: the peer goes silent; the connection lives through 110 s of silence and
/// ends by `SURVIVE_OUTAGE`.
#[test]
fn a_silent_peer_ends_at_survive_outage() {
    let mut h = Harness::new();
    let (a, _) = connected(&mut h);
    h.drop_to = Some(A);
    h.drop_from = Some(A);
    h.run_for(SURVIVE_OUTAGE - Duration::from_secs(10));
    assert_eq!(ended(&h, A, a.key), None, "alive at {:?}", h.now);
    h.run_for(Duration::from_secs(11));
    assert_eq!(ended(&h, A, a.key), Some(TransportError::Unreachable));
}
