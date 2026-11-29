//! The relay probe of the dial rule (specs/02-connectivity.md, rule 19a; D54): is a
//! contact's `host:port` a relay or the node itself?
//!
//! A probe sends `REGISTER` with an all-zero cookie from its own socket. A relay answers
//! `COOKIE` before any rate limit or signature check and creates no state (01-transport.md,
//! Relay rules 17–18 and 25). A QUIC endpoint drops the datagram: `0x01` is no QUIC packet.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use lattice_key::{NodeId, NodeKey};
use lattice_relay_proto::{IdError, RelayClient};
use tokio::net::UdpSocket;
use tokio::time::Instant;

use crate::tls;

/// How long a probe waits for a `COOKIE` before it calls `host:port` the node itself
/// (specs/02-connectivity.md, rule 19a; proposed).
pub const RELAY_PROBE_WAIT: Duration = Duration::from_secs(1);

/// `REGISTER`s one probe sends (rule 19a; proposed).
const PROBE_TRIES: u32 = 3;

/// Gap between two probe `REGISTER`s (rule 19a; proposed).
const PROBE_GAP: Duration = Duration::from_millis(300);

/// Largest datagram a probe reads: a `COOKIE` is 65 bytes.
const PROBE_BUF: usize = 512;

/// What answered a probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Probe {
    /// A relay, with the id its `COOKIE` carried: pin it on first contact (rule 21).
    Relay(NodeId),
    /// A relay whose `COOKIE` carried no id (`relay.no_id`, rule 24).
    RelayNoId,
    /// No relay answered within [`RELAY_PROBE_WAIT`]: dial the node itself.
    Silent,
}

/// Probes `at` for a relay, signing the `REGISTER`s with `key` (01-transport.md, Relay
/// rule 25: no id expected, so the relay checks no signature).
///
/// # Errors
///
/// The probe socket cannot bind. A send error counts as silence.
pub(crate) async fn probe_relay(key: &NodeKey, at: SocketAddr) -> std::io::Result<Probe> {
    let bind: SocketAddr = match at {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let udp = UdpSocket::bind(bind).await?;
    let start = Instant::now();
    let deadline = start + RELAY_PROBE_WAIT;
    let mut client = RelayClient::new(None);
    let mut buf = vec![0u8; PROBE_BUF];
    for n in 0..PROBE_TRIES {
        let Some(nonce) = tls::random_nonce() else {
            tracing::error!("os rng failed: relay probe skipped");
            return Ok(Probe::Silent);
        };
        let mut out = Vec::new();
        client.register(key, nonce, crate::socket::unix_secs(), &mut out);
        // A lost send is a lost datagram: the next try or the deadline covers it.
        if let Err(e) = udp.send_to(&out, at).await {
            tracing::debug!(%e, "relay probe send failed");
        }
        let until = if n.saturating_add(1) == PROBE_TRIES {
            deadline
        } else {
            (Instant::now() + PROBE_GAP).min(deadline)
        };
        if let Some(probe) = listen(&udp, at, &mut client, &mut buf, start, until).await {
            return Ok(probe);
        }
    }
    Ok(Probe::Silent)
}

/// Reads datagrams from `at` until `until`. `Some` once the client learned a relay id or
/// stopped on a `COOKIE` without one.
async fn listen(
    udp: &UdpSocket,
    at: SocketAddr,
    client: &mut RelayClient,
    buf: &mut [u8],
    start: Instant,
    until: Instant,
) -> Option<Probe> {
    loop {
        let (n, from) = match tokio::time::timeout_at(until, udp.recv_from(buf)).await {
            Ok(Ok(got)) => got,
            Ok(Err(_)) | Err(_) => return None,
        };
        if !crate::socket::same_endpoint(from, at) {
            continue;
        }
        let bytes = buf.get(..n).unwrap_or_default();
        // The event itself does not matter: the client pins or stops on a `COOKIE`.
        let _event = client.on_datagram(start.elapsed(), bytes);
        if let Some(id) = client.relay_id() {
            return Some(Probe::Relay(id));
        }
        if client.stopped() == Some(IdError::Missing) {
            return Some(Probe::RelayNoId);
        }
    }
}
