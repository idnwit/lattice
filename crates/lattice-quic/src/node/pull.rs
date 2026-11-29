//! Pulling transmits with one held datagram (12-node.md, rule 5): shared by the owner loop
//! and the harness, so the harness tests the loop's rule.

use super::{Node, Transmit};
use std::time::Duration;

/// The puller of one node: a datagram that met `WouldBlock` is held and goes out first;
/// until then `Node` is not pulled.
#[derive(Debug, Default)]
pub(crate) struct Pull {
    held: Option<Transmit>,
}

impl Pull {
    /// The held datagram, else the node's next one.
    pub(crate) fn next(&mut self, node: &mut Node, now: Duration) -> Option<Transmit> {
        self.held.take().or_else(|| node.poll_transmit(now))
    }

    /// Holds `t` after `WouldBlock`.
    pub(crate) fn hold(&mut self, t: Transmit) {
        self.held = Some(t);
    }

    /// A datagram waits for writability.
    pub(crate) fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// The held datagram, taken.
    pub(crate) fn take_held(&mut self) -> Option<Transmit> {
        self.held.take()
    }

    /// The held datagram's bytes.
    #[cfg(test)]
    pub(crate) fn held(&self) -> Option<&[u8]> {
        self.held.as_ref().map(|t| t.bytes.as_slice())
    }
}
