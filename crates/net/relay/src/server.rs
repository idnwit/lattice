use crate::types::{RelayPeerId, RelayTransmit};
use std::collections::BTreeMap;
use std::net::SocketAddr;

use crate::wire::RelayFrame;

/// Sans-IO relay server engine.
#[derive(Debug)]
pub struct RelayServerEngine<P> {
    registrations: BTreeMap<P, SocketAddr>,
}

impl<P> Default for RelayServerEngine<P> {
    fn default() -> Self {
        Self {
            registrations: BTreeMap::new(),
        }
    }
}

impl<P: RelayPeerId> RelayServerEngine<P> {
    /// Creates an empty relay server engine.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles one decoded frame from `source`.
    pub fn handle(&mut self, source: SocketAddr, frame: RelayFrame<P>) -> Vec<RelayTransmit> {
        match frame {
            RelayFrame::Register { peer } => {
                self.registrations.insert(peer, source);
                Vec::new()
            }
            RelayFrame::Send { to, payload } => {
                let Some((from, _)) = self
                    .registrations
                    .iter()
                    .find(|(_, endpoint)| **endpoint == source)
                    .map(|(peer, endpoint)| (peer.clone(), *endpoint))
                else {
                    return Vec::new();
                };
                let Some(dst) = self.registrations.get(&to).copied() else {
                    return Vec::new();
                };
                vec![RelayTransmit::new(
                    dst,
                    RelayFrame::Recv { from, payload }.encode(),
                )]
            }
            RelayFrame::Recv { .. } => Vec::new(),
        }
    }

    /// Number of registered peers.
    #[must_use]
    pub fn registration_count(&self) -> usize {
        self.registrations.len()
    }
}
