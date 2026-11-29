//! Dialing a contact by the dial rule (specs/02-connectivity.md, rule 19a; D54): the own
//! home relay, else a race of a relay probe and a direct QUIC Initial. Both legs run on
//! the node's one socket (12-node.md, rule 8).

use super::race::Won;
use super::{QuicConn, QuicTransport};
use crate::netcore::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{Conn, PathKind, TransportError};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::time::Instant;

/// The budget of one dial by the dial rule: race, registration and handshake
/// (specs/02-connectivity.md, rule 19a step 8; proposed).
pub const DIAL_BUDGET: Duration = Duration::from_secs(5);

/// A connection opened by [`QuicTransport::dial_at`].
#[derive(Debug)]
pub struct Dialed {
    conn: QuicConn,
    learned: Option<NodeId>,
}

impl Dialed {
    /// The connection.
    pub fn into_conn(self) -> QuicConn {
        self.conn
    }

    /// The relay id a probe learned for an unpinned relay: the host pins it, keyed by the
    /// relay `host:port` (specs/02-connectivity.md, rules 21 and 21a). `Some` only when the
    /// dial through that relay opened. `None` for a pinned relay, the home relay, or a
    /// direct dial.
    pub fn learned(&self) -> Option<NodeId> {
        self.learned
    }

    /// The path the dial took. [`PathKind::Direct`] means the node answered at `host:port`
    /// itself: a relay id pin for it is wrong, and the host removes it (rule 19a step 7).
    pub fn path(&self) -> PathKind {
        self.conn.path().kind()
    }
}

impl QuicTransport {
    /// Dials `peer` at `at`, the resolved `host:port` of its contact, on a new connection
    /// (specs/02-connectivity.md, rules 19 and 19a). `pin` is the dialer's relay id pin for
    /// that `host:port`; without one, the pin the node learned there on first contact
    /// counts (D54). The node keeps a learned id and drops its pin of an address where the
    /// node answered directly.
    ///
    /// The own home relay: through the home registration. Otherwise a relay probe and a
    /// direct QUIC Initial race; the first answer wins and the other leg is cancelled. A
    /// relay is registered at with the pin, else with the id its `COOKIE` named
    /// ([`Dialed::learned`]). Everything ends within [`DIAL_BUDGET`]. TLS pins `peer` on
    /// every path.
    ///
    /// # Errors
    ///
    /// As [`lattice_transport::Transport::connect`]; [`TransportError::RelayNoId`] when the
    /// relay sent no id and there is no pin; [`TransportError::Unreachable`] when no leg won
    /// within the budget.
    pub async fn dial_at(
        &self,
        peer: NodeId,
        at: SocketAddr,
        pin: Option<NodeId>,
    ) -> Result<Dialed, TransportError> {
        let deadline = Instant::now() + DIAL_BUDGET;
        if self.node.home_addr().is_some_and(|h| same_endpoint(h, at)) {
            tracing::debug!(?peer, %at, "dial through the home relay");
            let conn = self.via_relay(peer, None, deadline).await?;
            return Ok(Dialed {
                conn,
                learned: None,
            });
        }
        let kept = self.node.pin_of(at).await;
        let pin = pin.or(kept);
        let won = self.race(peer, at, deadline).await?;
        tracing::debug!(?peer, %at, relay = matches!(won, Won::Relay(_)), "dial race won");
        let (relay_id, learned) = match (won, pin) {
            (Won::Direct(conn), _) => {
                if kept.is_some() {
                    self.node.set_pin(at, None).await;
                }
                return Ok(Dialed {
                    conn,
                    learned: None,
                });
            }
            (Won::Relay(_), Some(pin)) => (pin, None),
            (Won::Relay(ProbeAnswer::Relay(id)), None) => (id, Some(id)),
            (Won::Relay(ProbeAnswer::RelayNoId), None) => return Err(TransportError::RelayNoId),
        };
        let conn = self.via_relay(peer, Some((at, relay_id)), deadline).await?;
        if let Some(id) = learned {
            self.node.set_pin(at, Some(id)).await;
        }
        Ok(Dialed { conn, learned })
    }

    /// The relay leg: a new connection to `peer` through `via`, else the home relay; the
    /// registration and the handshake end by `deadline` (rule 19a steps 6 and 8).
    /// Cancelling it closes the connection (12-node.md, rule 17).
    async fn via_relay(
        &self,
        peer: NodeId,
        via: Option<(SocketAddr, NodeId)>,
        deadline: Instant,
    ) -> Result<QuicConn, TransportError> {
        let left = deadline.saturating_duration_since(Instant::now());
        let dial = self.node.dial_relay(peer, via, left);
        match tokio::time::timeout_at(deadline, dial).await {
            Ok(got) => got.map(QuicConn::node),
            Err(_) => Err(TransportError::Unreachable),
        }
    }

    /// The direct leg: a new QUIC connection to `peer` at `at`, outside the reuse table.
    /// Cancelling it closes the connection (12-node.md, rule 17).
    pub(super) async fn direct_leg(
        &self,
        peer: NodeId,
        at: SocketAddr,
    ) -> Result<QuicConn, TransportError> {
        self.node.dial_at(peer, at).await.map(QuicConn::node)
    }
}
