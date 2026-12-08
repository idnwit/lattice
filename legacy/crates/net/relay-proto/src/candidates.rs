//! The address list of a `CANDIDATES` session record: where a node may be reached directly
//! (13-path-control.md › Direct paths, rules 26–34; D63, amended by D64). Only
//! [`crate::LinkRecord`] carries it, sealed in a session, so the relay never reads it.

use crate::codec::{ObservedAddr, addr_bytes};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

/// Most candidates in one `CANDIDATES` (13-path-control.md, rule 27; proposed).
pub const MAX_CANDIDATES: usize = 8;

/// One address on the wire: 16-byte IPv6 (IPv4 as v4-mapped) + 2-byte port.
const ADDR_LEN: usize = 18;

/// A node's candidate list: at most [`MAX_CANDIDATES`] addresses, each one a node could
/// listen on (rule 27).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Candidates(Vec<SocketAddr>);

/// Whether `addr` may be a candidate: a port, and an IP that names one host (rule 27).
fn usable(addr: SocketAddr) -> bool {
    let ip = addr.ip().to_canonical();
    let one_host = match ip {
        IpAddr::V4(v4) => !v4.is_unspecified() && !v4.is_multicast() && !v4.is_broadcast(),
        IpAddr::V6(v6) => !v6.is_unspecified() && !v6.is_multicast(),
    };
    addr.port() != 0 && one_host
}

impl Candidates {
    /// A list of `addrs` in their wire form (v4-mapped becomes IPv4). `None` for more than
    /// [`MAX_CANDIDATES`], or for an address no host listens on (rule 27).
    pub fn try_new(addrs: Vec<SocketAddr>) -> Option<Self> {
        if addrs.len() > MAX_CANDIDATES || !addrs.iter().all(|a| usable(*a)) {
            return None;
        }
        let canonical = addrs.into_iter().map(|a| ObservedAddr::new(a).addr());
        Some(Self(canonical.collect()))
    }

    /// The addresses, in the sender's order.
    pub fn addrs(&self) -> &[SocketAddr] {
        &self.0
    }

    /// `[n 1][addr 18 × n]`.
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let n = u8::try_from(self.0.len()).unwrap_or(u8::MAX);
        out.push(n);
        for addr in &self.0 {
            out.extend_from_slice(&addr_bytes(ObservedAddr::new(*addr)));
        }
    }

    /// Reads `[n 1][addr 18 × n]` from the front of `bytes`; returns the list and the rest.
    pub(crate) fn decode(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let (&n, rest) = bytes.split_first()?;
        let n = usize::from(n);
        if n > MAX_CANDIDATES {
            return None;
        }
        let (chunks, _) = rest.as_chunks::<ADDR_LEN>();
        let addrs: Vec<SocketAddr> = chunks.iter().take(n).map(|c| addr(*c)).collect();
        if addrs.len() != n {
            return None;
        }
        let rest = rest.get(n.checked_mul(ADDR_LEN)?..)?;
        Some((Self::try_new(addrs)?, rest))
    }
}

/// One wire address back to a socket address; [`Candidates::try_new`] makes a v4-mapped IP
/// IPv4.
fn addr(bytes: [u8; ADDR_LEN]) -> SocketAddr {
    let [ip @ .., hi, lo] = bytes;
    SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip)), u16::from_be_bytes([hi, lo]))
}

#[cfg(test)]
mod tests;
