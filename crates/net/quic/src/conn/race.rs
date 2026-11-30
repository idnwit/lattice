//! The race of the dial rule (specs/02-connectivity.md, rule 19a steps 3–9): a relay probe
//! and a direct QUIC Initial start together; the first answer wins and the other leg is
//! dropped, which cancels it. Both legs run on the node's one socket (12-node.md,
//! rule 8).

use super::{QuicConn, QuicTransport};
use lattice_key::NodeId;
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::TransportError;
use std::net::SocketAddr;
use tokio::time::Instant;

/// The leg that won.
pub(super) enum Won {
    /// A relay answered the probe (step 6).
    Relay(ProbeAnswer),
    /// The node completed the handshake (step 7).
    Direct(QuicConn),
}

/// The legs still running, and what a failed one left for the failure code (step 9).
#[derive(Default)]
struct Legs {
    probe_done: bool,
    direct_failed: Option<TransportError>,
}

impl Legs {
    /// A probe result: a win, or the leg is done.
    fn on_probe(&mut self, got: Result<Option<ProbeAnswer>, TransportError>) -> Option<Won> {
        match got {
            Ok(Some(answer)) => return Some(Won::Relay(answer)),
            Ok(None) => {}
            Err(e) => tracing::debug!(code = e.code(), "relay probe failed"),
        }
        self.probe_done = true;
        None
    }

    /// A direct result: a win, or the leg failed.
    fn on_direct(&mut self, got: Result<QuicConn, TransportError>) -> Option<Won> {
        match got {
            Ok(conn) => Some(Won::Direct(conn)),
            Err(e) => {
                tracing::debug!(code = e.code(), "direct leg failed");
                self.direct_failed = Some(e);
                None
            }
        }
    }

    fn done(&self) -> bool {
        self.probe_done && self.direct_failed.is_some()
    }

    /// Step 9: another key at the address is reported; anything else is unreachable.
    fn failure(&self) -> TransportError {
        match &self.direct_failed {
            Some(TransportError::IdentityMismatch) => TransportError::IdentityMismatch,
            _ => TransportError::Unreachable,
        }
    }
}

impl QuicTransport {
    /// Races the relay probe against the direct leg toward `at` until `deadline`.
    ///
    /// # Errors
    ///
    /// Neither leg won by `deadline` (step 9).
    pub(super) async fn race(
        &self,
        peer: NodeId,
        at: SocketAddr,
        deadline: Instant,
    ) -> Result<Won, TransportError> {
        let left = deadline.saturating_duration_since(Instant::now());
        let probe = self.node.probe(at, left);
        let direct = self.direct_leg(peer, at);
        tokio::pin!(probe, direct);
        let mut legs = Legs::default();
        let end = tokio::time::sleep_until(deadline);
        tokio::pin!(end);
        while !legs.done() {
            let won = tokio::select! {
                got = &mut probe, if !legs.probe_done => legs.on_probe(got),
                got = &mut direct, if legs.direct_failed.is_none() => legs.on_direct(got),
                () = &mut end => break,
            };
            if let Some(won) = won {
                return Ok(won);
            }
        }
        Err(legs.failure())
    }
}
