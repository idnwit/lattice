use super::*;
use crate::types::{RELAY_KEEPALIVE, worker_tag};
use crate::wire::RelayFrame;
use std::net::{IpAddr, Ipv4Addr};

type Frame = RelayFrame<[u8; 32]>;
type Verifier = fn(&[u8; 32], &[u8; 32], &[u8; 64]) -> VerifyDecision;
type Engine = RelayServerEngine<[u8; 32], Verifier, fn(&[u8]) -> [u8; 32]>;

/// Test policy: the signature is valid when it starts with the nonce.
fn verify(_: &[u8; 32], nonce: &[u8; 32], signature: &[u8; 64]) -> VerifyDecision {
    if signature[..32] == nonce[..] {
        VerifyDecision::Accept
    } else {
        VerifyDecision::Reject
    }
}

fn mac(data: &[u8]) -> [u8; 32] {
    let mut out = [7_u8; 32];
    for (index, byte) in data.iter().enumerate() {
        out[index % 32] = out[index % 32].wrapping_mul(31).wrapping_add(*byte);
    }
    out
}

fn engine(config: RelayServerConfig) -> Engine {
    RelayServerEngine::new(config, verify as Verifier, mac as fn(&[u8]) -> [u8; 32])
}

fn addr(host: u8, port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, host)), port)
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn signed(peer: u8, nonce: [u8; 32]) -> Frame {
    let mut signature = [0; 64];
    signature[..32].copy_from_slice(&nonce);
    Frame::Register {
        peer: [peer; 32],
        nonce,
        signature,
    }
}

fn reply(out: &RelayServerOutput) -> (SocketAddr, Frame) {
    let transmit = out.transmit().expect("a datagram out");
    let frame = Frame::decode(transmit.bytes()).expect("frame");
    (transmit.to(), frame)
}

fn nonce_at(engine: &mut Engine, source: SocketAddr, now: Duration) -> [u8; 32] {
    let out = engine.handle_at(source, signed(0, [0; 32]), now);
    let (to, Frame::Challenge { nonce, observed }) = reply(&out) else {
        panic!("case=challenge");
    };
    assert_eq!((to, observed), (source, source), "case=observed");
    nonce
}

fn register(engine: &mut Engine, peer: u8, source: SocketAddr, now: Duration) -> RelayServerOutput {
    let nonce = nonce_at(engine, source, now);
    engine.handle_at(source, signed(peer, nonce), now)
}

fn hello(engine: &mut Engine, client: SocketAddr, peer: u8, now: Duration) -> RelayServerOutput {
    let frame = Frame::ByWorker {
        tag: worker_tag(&[peer; 32]),
        payload: Bytes::from_static(b"hi"),
    };
    engine.handle_at(client, frame, now)
}

fn answer(engine: &mut Engine, worker: SocketAddr, client: SocketAddr, now: Duration) -> bool {
    let frame = Frame::ByClient {
        client,
        payload: Bytes::from_static(b"yo"),
    };
    engine.handle_at(worker, frame, now).transmit().is_some()
}

#[test]
fn forwarding_names_the_client_and_the_worker() {
    let mut engine = engine(RelayServerConfig::default());
    let (worker, client) = (addr(1, 1), addr(2, 2));
    register(&mut engine, 1, worker, Duration::ZERO);
    let (to, frame) = reply(&hello(&mut engine, client, 1, Duration::ZERO));
    assert_eq!(to, worker, "case=cx_13");
    assert_eq!(
        frame,
        Frame::ByClient {
            client,
            payload: Bytes::from_static(b"hi")
        }
    );
    let out = engine.handle_at(
        worker,
        Frame::ByClient {
            client,
            payload: Bytes::from_static(b"yo"),
        },
        Duration::ZERO,
    );
    let (to, frame) = reply(&out);
    assert_eq!(to, client, "case=cx_73");
    assert_eq!(
        frame,
        Frame::ByWorker {
            tag: worker_tag(&[1; 32]),
            payload: Bytes::from_static(b"yo")
        }
    );
    let status = engine.snapshot();
    assert_eq!(status.len(), 1);
    assert_eq!(
        (status[0].sent(), status[0].received()),
        (1, 1),
        "case=counts"
    );
    let seen = status[0].clients()[0];
    assert_eq!(
        (seen.address(), seen.sent(), seen.received()),
        (client, 1, 1)
    );
}

#[test]
fn a_replayed_register_from_another_address_is_refused() {
    let mut engine = engine(RelayServerConfig::default());
    let (worker, thief) = (addr(1, 1), addr(9, 9));
    let nonce = nonce_at(&mut engine, worker, Duration::ZERO);
    engine.handle_at(worker, signed(1, nonce), Duration::ZERO);
    let replay = engine.handle_at(thief, signed(1, nonce), Duration::ZERO);
    assert!(replay.transmit().is_some(), "case=still_challenged");
    assert_eq!(engine.snapshot()[0].address(), worker, "case=cx_50");
}

#[test]
fn a_nonce_survives_one_epoch_rollover_and_no_more() {
    let config = RelayServerConfig::default();
    let epoch = config.challenge_ttl / 2;
    let mut engine = engine(config);
    let worker = addr(1, 1);
    let nonce = nonce_at(&mut engine, worker, Duration::ZERO);
    let out = engine.handle_at(worker, signed(1, nonce), epoch);
    assert_eq!(engine.registration_count(), 1, "case=previous_epoch");
    let (_, Frame::Challenge { nonce: fresh, .. }) = reply(&out) else {
        panic!("case=challenge");
    };
    assert_ne!(fresh, nonce, "case=rotated");
    let late = register_with(&mut engine, 2, addr(2, 2), nonce, epoch * 2);
    assert!(late.refused().is_none());
    assert_eq!(engine.registration_count(), 0, "case=expired_and_stale");
}

fn register_with(
    engine: &mut Engine,
    peer: u8,
    source: SocketAddr,
    nonce: [u8; 32],
    now: Duration,
) -> RelayServerOutput {
    engine.handle_at(source, signed(peer, nonce), now)
}

#[test]
fn a_bad_signature_installs_nothing() {
    let mut engine = engine(RelayServerConfig::default());
    let worker = addr(1, 1);
    let nonce = nonce_at(&mut engine, worker, Duration::ZERO);
    let frame = Frame::Register {
        peer: [1; 32],
        nonce,
        signature: [0; 64],
    };
    engine.handle_at(worker, frame, Duration::ZERO);
    assert_eq!(engine.registration_count(), 0);
}

#[test]
fn caps_refuse_new_workers_and_never_displace_live_ones() {
    let config = RelayServerConfig {
        max_registrations: 3,
        max_registrations_per_ip: 2,
        ..RelayServerConfig::default()
    };
    let mut engine = engine(config);
    register(&mut engine, 1, addr(1, 1), Duration::ZERO);
    register(&mut engine, 2, addr(1, 2), Duration::ZERO);
    let third = register(&mut engine, 3, addr(1, 3), Duration::ZERO);
    assert_eq!(third.refused(), Some(RelayRefusal::PerIp), "case=per_ip");
    register(&mut engine, 4, addr(2, 1), Duration::ZERO);
    let full = register(&mut engine, 5, addr(3, 1), Duration::ZERO);
    assert_eq!(full.refused(), Some(RelayRefusal::Total), "case=total");
    assert_eq!(engine.registration_count(), 3);
    let renew = register(&mut engine, 1, addr(1, 1), seconds(5));
    assert_eq!(renew.refused(), None, "case=renewal_at_the_bound");
}

#[test]
fn an_equal_tag_keeps_the_live_worker() {
    let mut engine = engine(RelayServerConfig::default());
    let mut other = [1; 32];
    other[31] = 2;
    register(&mut engine, 1, addr(1, 1), Duration::ZERO);
    let nonce = nonce_at(&mut engine, addr(2, 2), Duration::ZERO);
    let mut signature = [0; 64];
    signature[..32].copy_from_slice(&nonce);
    let frame = Frame::Register {
        peer: other,
        nonce,
        signature,
    };
    let out = engine.handle_at(addr(2, 2), frame, Duration::ZERO);
    assert_eq!(out.refused(), Some(RelayRefusal::TagTaken));
    assert_eq!(engine.snapshot()[0].address(), addr(1, 1));
}

#[test]
fn a_worker_address_change_moves_the_registration() {
    let mut engine = engine(RelayServerConfig::default());
    let client = addr(9, 9);
    register(&mut engine, 1, addr(1, 1), Duration::ZERO);
    hello(&mut engine, client, 1, Duration::ZERO);
    register(&mut engine, 1, addr(1, 2), seconds(1));
    assert!(
        !answer(&mut engine, addr(1, 1), client, seconds(1)),
        "case=old"
    );
    assert!(
        answer(&mut engine, addr(1, 2), client, seconds(1)),
        "case=new"
    );
}

#[test]
fn only_a_recent_client_receives_and_only_client_datagrams_extend_it() {
    let mut engine = engine(RelayServerConfig::default());
    let (worker, client, stranger) = (addr(1, 1), addr(2, 2), addr(3, 3));
    register(&mut engine, 1, worker, Duration::ZERO);
    hello(&mut engine, client, 1, Duration::ZERO);
    assert!(
        !answer(&mut engine, worker, stranger, Duration::ZERO),
        "case=stranger"
    );
    assert!(
        !answer(&mut engine, stranger, client, Duration::ZERO),
        "case=unregistered"
    );
    register(&mut engine, 1, worker, seconds(20));
    assert!(
        answer(&mut engine, worker, client, seconds(29)),
        "case=inside_ttl"
    );
    assert!(
        !answer(&mut engine, worker, client, seconds(30)),
        "case=cx_73_expired"
    );
}

#[test]
fn the_client_silent_longest_gives_way() {
    let config = RelayServerConfig {
        max_clients: 2,
        ..RelayServerConfig::default()
    };
    let mut engine = engine(config);
    let worker = addr(1, 1);
    let (a, b, c) = (addr(2, 1), addr(2, 2), addr(2, 3));
    register(&mut engine, 1, worker, Duration::ZERO);
    hello(&mut engine, a, 1, seconds(1));
    hello(&mut engine, b, 1, seconds(2));
    hello(&mut engine, a, 1, seconds(3));
    hello(&mut engine, c, 1, seconds(4));
    assert!(answer(&mut engine, worker, a, seconds(4)), "case=a_kept");
    assert!(
        !answer(&mut engine, worker, b, seconds(4)),
        "case=b_evicted"
    );
    assert!(answer(&mut engine, worker, c, seconds(4)), "case=c_added");
}

#[test]
fn expiry_follows_the_earliest_deadline() {
    let config = RelayServerConfig::default();
    let mut engine = engine(config);
    register(&mut engine, 1, addr(1, 1), Duration::ZERO);
    assert_eq!(engine.next_deadline(), Some(config.registration_ttl));
    hello(&mut engine, addr(2, 2), 1, RELAY_KEEPALIVE);
    engine.expire(config.registration_ttl);
    assert_eq!(engine.registration_count(), 0);
    assert_eq!(
        engine.next_deadline(),
        None,
        "case=clients_dropped_with_worker"
    );
}

#[test]
fn an_unknown_tag_or_own_tag_is_dropped() {
    let mut engine = engine(RelayServerConfig::default());
    let worker = addr(1, 1);
    register(&mut engine, 1, worker, Duration::ZERO);
    assert!(
        hello(&mut engine, addr(2, 2), 2, Duration::ZERO)
            .transmit()
            .is_none()
    );
    assert!(
        hello(&mut engine, worker, 1, Duration::ZERO)
            .transmit()
            .is_none()
    );
}
