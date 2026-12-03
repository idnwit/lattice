//! `CANDIDATES`: the addresses where a node may be reached directly, signed by its node key
//! for one peer and sent end to end inside `SEND`/`RECV` (13-path-control.md › Direct
//! paths, rules 26–34; D63). The relay never reads it.

use crate::codec::{ObservedAddr, addr_bytes};
use lattice_key::{NodeId, NodeKey, Signature};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

/// Most candidates in one `CANDIDATES` (13-path-control.md, rule 27; proposed).
pub const MAX_CANDIDATES: usize = 8;

/// The type byte: peer control.
const KIND: u8 = 0x32;

/// One address on the wire: 16-byte IPv6 (IPv4 as v4-mapped) + 2-byte port.
const ADDR_LEN: usize = 18;

/// The signature context (rule 33). With it the signed bytes are 61 + 18·n long, never
/// the 72 bytes of a `REGISTER`, and never the stateless reset context.
const CONTEXT: &[u8] = b"lattice/1 candidates";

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

/// The bytes the sender signs: the context, `dst`, `seq` and the list (rule 33).
fn signed_bytes(dst: &NodeId, seq: u64, list: &Candidates) -> Vec<u8> {
    let mut out = Vec::with_capacity(CONTEXT.len().saturating_add(250));
    out.extend_from_slice(CONTEXT);
    out.extend_from_slice(dst.as_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    list.encode(&mut out);
    out
}

/// One `CANDIDATES` message:
/// `[0x32][dst node_id 32][seq 8][n 1][addr 18 × n][sig 64]` (rules 27, 32–33).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedCandidates {
    dst: NodeId,
    seq: u64,
    list: Candidates,
    sig: Signature,
}

impl SignedCandidates {
    /// `list`, signed by `key` for the peer `dst` with `seq` (rule 33).
    pub fn sign(key: &NodeKey, dst: NodeId, seq: u64, list: Candidates) -> Self {
        let sig = key.sign(&signed_bytes(&dst, seq, &list));
        Self {
            dst,
            seq,
            list,
            sig,
        }
    }

    /// The sender's sequence number: the replay guard (rule 32).
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// The list, only when `signer` signed it for `me` (rule 32). The `seq` check is the
    /// receiver's: it holds the highest `seq` accepted.
    pub fn open(&self, signer: &NodeId, me: &NodeId) -> Option<&Candidates> {
        if self.dst != *me {
            return None;
        }
        let bytes = signed_bytes(&self.dst, self.seq, &self.list);
        signer.verify(&bytes, &self.sig).ok()?;
        Some(&self.list)
    }

    /// Appends the wire form.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.push(KIND);
        out.extend_from_slice(self.dst.as_bytes());
        out.extend_from_slice(&self.seq.to_be_bytes());
        self.list.encode(out);
        out.extend_from_slice(&self.sig.to_bytes());
    }

    /// Decodes one `CANDIDATES`; `None` for another type, a short message, a bad `dst`, or
    /// a list [`Candidates::try_new`] refuses. Bytes after `sig` are ignored. The signature
    /// is checked by [`SignedCandidates::open`]. Never panics.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&kind, rest) = bytes.split_first()?;
        if kind != KIND {
            return None;
        }
        let (dst, rest) = rest.split_first_chunk::<32>()?;
        let dst = NodeId::try_from_bytes(*dst).ok()?;
        let (seq, rest) = rest.split_first_chunk::<8>()?;
        let (list, rest) = Candidates::decode(rest)?;
        let (sig, _) = rest.split_first_chunk::<64>()?;
        Some(Self {
            dst,
            seq: u64::from_be_bytes(*seq),
            list,
            sig: Signature::from_bytes(*sig),
        })
    }
}

#[cfg(test)]
mod tests;
