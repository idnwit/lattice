//! `RelayEngine::peers`: the read-only snapshot behind the status page (bins/relay/README.md,
//! Status page rules 4–5).

use super::*;

fn peers_addr(seed: u8) -> SocketAddr {
    SocketAddr::from(([192, 0, 2, seed], 1))
}

#[test]
fn a_registration_appears_with_its_age_and_expiry() {
    let mut engine = engine(Duration::from_secs(60));
    let a = key(1);
    register(&mut engine, &a, peers_addr(1), Token::from_bytes([1; 8]));
    let peers = engine.peers(at(Duration::from_secs(10)));
    assert_eq!(peers.len(), 1, "case=one registration");
    let p = &peers[0];
    assert_eq!(p.node_id, a.node_id(), "case=node id");
    assert_eq!(p.addr, peers_addr(1), "case=addr");
    assert_eq!(p.since, Duration::from_secs(10), "case=since");
    assert_eq!(
        p.last_keepalive,
        Duration::from_secs(10),
        "case=last keepalive at register"
    );
    assert_eq!(p.expires_in, Duration::from_secs(50), "case=expires in");
}

#[test]
fn a_keepalive_resets_last_keepalive_and_keeps_since() {
    let mut engine = engine(Duration::from_secs(60));
    let a = key(1);
    let src = peers_addr(1);
    let tok = register(&mut engine, &a, src, Token::from_bytes([1; 8]));
    let mut wire = Vec::new();
    encode(&RelayMsg::Keepalive { token: tok }, &mut wire);
    let out = engine.handle(
        at(Duration::from_secs(20)),
        src,
        &wire,
        Token::from_bytes([9; 8]),
    );
    assert!(
        matches!(out, EngineOutput::Reply(_)),
        "case=keepalive answered"
    );
    let p = engine.peers(at(Duration::from_secs(25)))[0].clone();
    assert_eq!(
        p.last_keepalive,
        Duration::from_secs(5),
        "case=last keepalive reset"
    );
    assert_eq!(p.since, Duration::from_secs(25), "case=since unchanged");
    assert_eq!(
        p.expires_in,
        Duration::from_secs(55),
        "case=expiry extended"
    );
}

#[test]
fn an_expired_registration_is_absent() {
    let mut engine = engine(Duration::from_secs(60));
    register(
        &mut engine,
        &key(1),
        peers_addr(1),
        Token::from_bytes([1; 8]),
    );
    assert!(
        engine.peers(at(Duration::from_secs(59))).len() == 1,
        "case=still live"
    );
    assert!(
        engine.peers(at(Duration::from_secs(61))).is_empty(),
        "case=expired"
    );
}
