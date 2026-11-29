//! The relay leg of the dial rule (specs/02-connectivity.md, rule 19a; D54): is a contact's
//! `host:port` a relay?
//!
//! The probe sends `REGISTER`s with all-zero `node_id`, signature and cookie from its own
//! socket (01-transport.md, Relay rule 29). They name no node. A relay answers `COOKIE`
//! before it reads either field and creates no state (Relay rules 17–18). A QUIC endpoint
//! drops them: `0x01` is no QUIC packet. The probe reads only a `COOKIE` from the probed
//! `ip:port` that echoes one of its nonces (rule 19a step 4), so Paths rule 10 never sees it.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use lattice_relay_proto::{ProbeAnswer, encode_probe, probe_answer};
use tokio::net::UdpSocket;
use tokio::time::Instant;

use crate::tls;

/// The budget of one dial by the dial rule: race, registration and handshake
/// (specs/02-connectivity.md, rule 19a step 8; proposed).
pub const DIAL_BUDGET: Duration = Duration::from_secs(5);

/// Gap before the second probe; each later gap doubles: probes at 0, 0.3, 0.9, 2.1 and
/// 4.5 s within [`DIAL_BUDGET`] (rule 19a step 3; proposed).
const PROBE_FIRST_GAP: Duration = Duration::from_millis(300);

/// Most probes one race sends; the budget ends the race before a sixth.
const PROBE_MAX: usize = 5;

/// Largest datagram a probe reads: a `COOKIE` is 65 bytes.
const PROBE_BUF: usize = 512;

/// Probes `at` until a relay answers or `until`. `None`: no relay answered.
///
/// # Errors
///
/// The probe socket cannot bind. A send error counts as a lost datagram.
pub(crate) async fn probe_relay(
    at: SocketAddr,
    until: Instant,
) -> std::io::Result<Option<ProbeAnswer>> {
    let bind: SocketAddr = match at {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let udp = UdpSocket::bind(bind).await?;
    let mut nonces = Vec::with_capacity(PROBE_MAX);
    let mut buf = vec![0u8; PROBE_BUF];
    let mut gap = PROBE_FIRST_GAP;
    let mut next = Instant::now();
    while next < until && nonces.len() < PROBE_MAX {
        let Some(nonce) = tls::random_nonce() else {
            tracing::error!("os rng failed: relay probe skipped");
            break;
        };
        nonces.push(nonce);
        let mut out = Vec::new();
        encode_probe(nonce, crate::socket::unix_secs(), &mut out);
        // A lost send is a lost datagram: the next probe or the budget covers it.
        if let Err(e) = udp.send_to(&out, at).await {
            tracing::debug!(%e, "relay probe send failed");
        }
        next += gap;
        gap = gap.saturating_mul(2);
        let listen_until = if nonces.len() < PROBE_MAX {
            next.min(until)
        } else {
            until
        };
        if let Some(answer) = listen(&udp, at, &nonces, &mut buf, listen_until).await {
            return Ok(Some(answer));
        }
    }
    // No more probes: the rest of the budget may still bring a late answer.
    Ok(listen(&udp, at, &nonces, &mut buf, until).await)
}

/// Reads datagrams until `until`. `Some` on a `COOKIE` from `at` echoing one of `nonces`.
async fn listen(
    udp: &UdpSocket,
    at: SocketAddr,
    nonces: &[[u8; 16]],
    buf: &mut [u8],
    until: Instant,
) -> Option<ProbeAnswer> {
    loop {
        let (n, from) = match tokio::time::timeout_at(until, udp.recv_from(buf)).await {
            Ok(Ok(got)) => got,
            Ok(Err(_)) | Err(_) => return None,
        };
        if !crate::socket::same_endpoint(from, at) {
            continue;
        }
        if let Some(answer) = probe_answer(buf.get(..n).unwrap_or_default(), nonces) {
            return Some(answer);
        }
    }
}
