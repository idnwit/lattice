use crate::types::{RelayPeerId, RelayTransmit};
use bytes::Bytes;
use std::net::SocketAddr;

use crate::wire::RelayFrame;

/// Sans-IO relay client helper used by a peer-link engine.
#[derive(Debug)]
pub struct RelayClientEngine<P> {
    peer: P,
    relay: SocketAddr,
    registered: bool,
}

impl<P: RelayPeerId> RelayClientEngine<P> {
    /// Creates a client for `peer` using `relay`.
    #[must_use]
    pub const fn new(peer: P, relay: SocketAddr) -> Self {
        Self {
            peer,
            relay,
            registered: false,
        }
    }

    /// Registration transmit, emitted once by this simple skeleton.
    pub fn start(&mut self) -> Option<RelayTransmit> {
        if self.registered {
            return None;
        }
        self.registered = true;
        Some(RelayTransmit::new(
            self.relay,
            RelayFrame::Register {
                peer: self.peer.clone(),
            }
            .encode(),
        ))
    }

    /// Wraps peer payload in a relay send datagram.
    #[must_use]
    pub fn send_to_peer(&self, peer: P, payload: Bytes) -> RelayTransmit {
        RelayTransmit::new(self.relay, RelayFrame::Send { to: peer, payload }.encode())
    }

    /// Relay endpoint.
    #[must_use]
    pub const fn relay(&self) -> SocketAddr {
        self.relay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_registers_once_and_exposes_relay() {
        let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
        let mut client = RelayClientEngine::new([4; 32], relay);
        assert!(client.start().is_some(), "case=first_register");
        assert!(client.start().is_none(), "case=second_register");
        assert_eq!(client.relay(), relay, "case=relay");
    }
}
