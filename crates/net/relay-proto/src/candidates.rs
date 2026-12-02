//! `CANDIDATES`: the addresses where a node may be reached directly, sent end to end to a
//! peer inside `SEND`/`RECV` (13-path-control.md › Direct paths, rules 26–29; D63). The
//! relay never reads it.

use crate::codec::{ObservedAddr, addr_bytes};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

/// Most candidates in one `CANDIDATES` (13-path-control.md, rule 27; proposed).
pub const MAX_CANDIDATES: usize = 8;

/// The type byte: peer control.
const KIND: u8 = 0x32;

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

    /// Appends the wire form: `[0x32][n 1][addr 18 × n]`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let n = u8::try_from(self.0.len()).unwrap_or(u8::MAX);
        out.extend_from_slice(&[KIND, n]);
        for addr in &self.0 {
            out.extend_from_slice(&addr_bytes(ObservedAddr::new(*addr)));
        }
    }

    /// Decodes one `CANDIDATES`; `None` for another type, a short message, or a list
    /// [`Candidates::try_new`] refuses. Bytes after the last address are ignored. Never
    /// panics.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let [kind, n, rest @ ..] = bytes else {
            return None;
        };
        if *kind != KIND || usize::from(*n) > MAX_CANDIDATES {
            return None;
        }
        let (chunks, _) = rest.as_chunks::<ADDR_LEN>();
        let n = usize::from(*n);
        let addrs: Vec<SocketAddr> = chunks.iter().take(n).map(|c| addr(*c)).collect();
        if addrs.len() != n {
            return None;
        }
        Self::try_new(addrs)
    }
}

/// One wire address back to a socket address; a v4-mapped IP becomes IPv4 later.
fn addr(bytes: [u8; ADDR_LEN]) -> SocketAddr {
    let [ip @ .., hi, lo] = bytes;
    SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip)), u16::from_be_bytes([hi, lo]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(a: [u8; 4], port: u16) -> SocketAddr {
        SocketAddr::from((a, port))
    }

    /// 13-path-control.md, rule 27: the bytes of a two-address list.
    #[test]
    fn candidates_have_their_wire_form() {
        let c = Candidates::try_new(vec![v4([203, 0, 113, 5], 0x1234), v4([10, 0, 0, 7], 7)])
            .expect("valid");
        let mut wire = Vec::new();
        c.encode(&mut wire);
        let mut want = vec![0x32, 2];
        want.extend_from_slice(&[0; 10]);
        want.extend_from_slice(&[0xff, 0xff, 203, 0, 113, 5, 0x12, 0x34]);
        want.extend_from_slice(&[0; 10]);
        want.extend_from_slice(&[0xff, 0xff, 10, 0, 0, 7, 0, 7]);
        assert_eq!(wire, want);
        assert_eq!(Candidates::decode(&wire), Some(c.clone()));
        let mut longer = wire.clone();
        longer.extend_from_slice(&[1, 2, 3]);
        assert_eq!(
            Candidates::decode(&longer),
            Some(c),
            "trailing bytes ignored"
        );
        assert_eq!(
            Candidates::decode(&wire[..wire.len().saturating_sub(1)]),
            None,
            "short"
        );
        assert_eq!(Candidates::decode(&[0x31, 0]), None, "another type");
        assert_eq!(Candidates::decode(&[0x32, 0]), Some(Candidates::default()));
    }

    /// Rule 27: more than `MAX_CANDIDATES`, or an address no host listens on, refuses the
    /// whole list.
    #[test]
    fn a_long_list_or_a_bad_address_is_refused() {
        let nine = (1..=9).map(|p| v4([10, 0, 0, 1], p)).collect();
        assert_eq!(Candidates::try_new(nine), None, "case=nine");
        let mut wire = vec![0x32, 9];
        wire.extend_from_slice(&[1; 162]);
        assert_eq!(Candidates::decode(&wire), None, "case=nine on the wire");
        let bad = [
            ("port 0", v4([10, 0, 0, 1], 0)),
            ("unspecified", v4([0, 0, 0, 0], 9)),
            ("multicast", v4([224, 0, 0, 1], 9)),
            ("broadcast", v4([255, 255, 255, 255], 9)),
            (
                "v6 unspecified",
                SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), 9),
            ),
            ("v6 multicast", "[ff02::1]:9".parse().expect("addr")),
        ];
        for (name, addr) in bad {
            assert_eq!(Candidates::try_new(vec![addr]), None, "case={name}");
        }
    }
}
