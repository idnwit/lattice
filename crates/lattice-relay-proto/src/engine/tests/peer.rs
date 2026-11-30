//! The relay and the peer ping (13-path-control.md, Wire rules 2 and 6): a `PEER_PING`
//! rides a `SEND` payload end to end, and a raw one is dropped (Relay rule 5).

use super::*;
use crate::PeerMsg;

#[test]
fn a_peer_ping_rides_a_send_to_the_peer_unread() {
    let mut engine = engine(Duration::from_secs(60));
    let (a, b) = (key(1), key(2));
    let a_addr = SocketAddr::from(([192, 0, 2, 1], 1));
    let b_addr = SocketAddr::from(([192, 0, 2, 2], 2));
    let tok_a = register(&mut engine, &a, a_addr, Token::from_bytes([1; 8]));
    register(&mut engine, &b, b_addr, Token::from_bytes([2; 8]));
    let ping = PeerMsg::Ping(u64::MAX).encode();
    let mut wire = Vec::new();
    let send = RelayMsg::Send {
        token: tok_a,
        dst: b.node_id(),
        packet: &ping,
    };
    encode(&send, &mut wire);
    let out = engine.handle(at(Duration::ZERO), a_addr, &wire, Token::from_bytes([9; 8]));
    let EngineOutput::Forward(t) = out else {
        panic!("expected Forward, got {out:?}")
    };
    assert_eq!(t.dst(), b_addr);
    let Ok(RelayMsg::Recv { src, packet }) = decode(t.bytes()) else {
        panic!("expected RECV")
    };
    assert_eq!(src, a.node_id());
    assert_eq!(PeerMsg::decode(packet), Some(PeerMsg::Ping(u64::MAX)));
}

#[test]
fn a_raw_peer_ping_is_dropped() {
    let mut engine = engine(Duration::from_secs(60));
    let src = SocketAddr::from(([192, 0, 2, 1], 1));
    for msg in [PeerMsg::Ping(1), PeerMsg::Pong(1)] {
        let out = engine.handle(
            at(Duration::ZERO),
            src,
            &msg.encode(),
            Token::from_bytes([9; 8]),
        );
        assert!(matches!(out, EngineOutput::Drop), "case={msg:?}");
    }
}
