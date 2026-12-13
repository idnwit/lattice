//! Worker link presentation from the connection and the core state
//! (RC-16 to RC-21 of `docs/specs/ui/06-reconnect.md`, FB-27).

use lattice_deck_model::{LinkPath, LinkState};
use lattice_link_contract::{PathKind, PeerState};
use lattice_node::PeerStatus;

/// The worker connection as the deck binding sees it (RC-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Connection {
    /// The first dial is in flight.
    Dialing,
    /// A connection is open.
    Open,
    /// The connection closed or a dial failed.
    Closed {
        /// Reliable error code of the close or the failed dial (RC-21).
        code: &'static str,
    },
}

/// The link the chrome shows for `connection` and the core `status`.
///
/// `relay_host` names the relay after ` · via ` on a relay path (FB-4).
pub(crate) fn present(
    connection: Connection,
    status: Option<PeerStatus>,
    relay_host: &str,
) -> LinkState {
    match connection {
        Connection::Dialing => LinkState::Connecting,
        Connection::Closed { code } => LinkState::Offline { code },
        Connection::Open => core(status, relay_host),
    }
}

/// RC-20: an open connection presents the core state and path.
fn core(status: Option<PeerStatus>, relay_host: &str) -> LinkState {
    let Some(status) = status else {
        return LinkState::Connecting;
    };
    let path = status.path.map(|kind| link_path(kind, relay_host));
    match (status.state, path, status.rtt) {
        (Some(PeerState::Up), Some(path), Some(rtt)) => LinkState::Connected {
            path,
            rtt_ms: u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX),
        },
        (Some(PeerState::Stalled), Some(path), _) => LinkState::Stalled { path },
        (Some(PeerState::Lost), _, _) => LinkState::Offline {
            code: PeerState::Lost.code(),
        },
        // FB-27: `up` without a reported path or RTT presents as connecting.
        _ => LinkState::Connecting,
    }
}

fn link_path(kind: PathKind, relay_host: &str) -> LinkPath {
    match kind {
        PathKind::Direct => LinkPath::Direct,
        PathKind::Relayed => LinkPath::Relay {
            host: relay_host.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const RELAY: &str = "192.0.2.7";

    fn status(state: PeerState, path: Option<PathKind>, rtt_ms: Option<u64>) -> PeerStatus {
        PeerStatus {
            state: Some(state),
            path,
            rtt: rtt_ms.map(Duration::from_millis),
        }
    }

    fn relay() -> LinkPath {
        LinkPath::Relay {
            host: RELAY.to_owned(),
        }
    }

    type Case = (&'static str, Connection, Option<PeerStatus>, LinkState);

    /// RC-21: no open connection presents the connection alone.
    fn connection_cases() -> Vec<Case> {
        let up_direct = status(PeerState::Up, Some(PathKind::Direct), Some(18));
        vec![
            (
                "dialing",
                Connection::Dialing,
                Some(up_direct),
                LinkState::Connecting,
            ),
            (
                "closed",
                Connection::Closed {
                    code: "reliable.closed",
                },
                Some(up_direct),
                LinkState::Offline {
                    code: "reliable.closed",
                },
            ),
            (
                "open-no-status",
                Connection::Open,
                None,
                LinkState::Connecting,
            ),
            (
                "open-connecting",
                Connection::Open,
                Some(status(PeerState::Connecting, None, None)),
                LinkState::Connecting,
            ),
        ]
    }

    /// RC-20, FB-27: an open connection presents the core state.
    fn core_cases() -> Vec<Case> {
        let up_direct = status(PeerState::Up, Some(PathKind::Direct), Some(18));
        vec![
            (
                "up-direct",
                Connection::Open,
                Some(up_direct),
                LinkState::Connected {
                    path: LinkPath::Direct,
                    rtt_ms: 18,
                },
            ),
            (
                "up-relay",
                Connection::Open,
                Some(status(PeerState::Up, Some(PathKind::Relayed), Some(64))),
                LinkState::Connected {
                    path: relay(),
                    rtt_ms: 64,
                },
            ),
            (
                "up-without-rtt",
                Connection::Open,
                Some(status(PeerState::Up, Some(PathKind::Direct), None)),
                LinkState::Connecting,
            ),
            (
                "up-without-path",
                Connection::Open,
                Some(status(PeerState::Up, None, Some(5))),
                LinkState::Connecting,
            ),
            (
                "stalled",
                Connection::Open,
                Some(status(
                    PeerState::Stalled,
                    Some(PathKind::Relayed),
                    Some(64),
                )),
                LinkState::Stalled { path: relay() },
            ),
            (
                "core-lost-keeps-connection",
                Connection::Open,
                Some(status(PeerState::Lost, None, None)),
                LinkState::Offline { code: "peer.lost" },
            ),
        ]
    }

    // RC-20, RC-21, FB-27: the link follows the connection, then the core.
    #[test]
    fn the_link_follows_the_connection_then_the_core_state() {
        for (name, connection, status, want) in connection_cases().into_iter().chain(core_cases()) {
            assert_eq!(present(connection, status, RELAY), want, "case={name}");
        }
    }
}
