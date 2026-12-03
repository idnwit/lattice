//! Where a link frame came from: its path, and the source the DoS limits count
//! (16-link-handshake.md, rules 10, 16, 37).

use lattice_key::NodeId;
use std::net::{IpAddr, SocketAddr};

/// One way to reach a peer (rule 37).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Path {
    /// Raw datagrams to this address.
    Direct(SocketAddr),
    /// `SEND`/`RECV` through the registration at this relay address.
    Relay(SocketAddr),
}

impl Path {
    /// A direct path; the address is canonical, so v4 and v4-mapped compare equal.
    pub fn direct(addr: SocketAddr) -> Self {
        Self::Direct(canonical(addr))
    }

    /// A relay path through the relay at `relay`.
    pub fn relay(relay: SocketAddr) -> Self {
        Self::Relay(canonical(relay))
    }

    /// The address it sends to: the peer's, or the relay's.
    pub fn addr(self) -> SocketAddr {
        let (Self::Direct(a) | Self::Relay(a)) = self;
        a
    }
}

fn canonical(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(addr.ip().to_canonical(), addr.port())
}

/// A DoS source (rule 16): an IPv4 address, an IPv6 /48, or a relay registration and the
/// `RECV` `src` it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// An IPv4 address.
    V4([u8; 4]),
    /// An IPv6 /48.
    V6([u8; 6]),
    /// A relay address and the `RECV` `src`.
    Relay(SocketAddr, NodeId),
}

/// A frame's path, and on a relay path the `RECV` `src`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    path: Path,
    src: Option<NodeId>,
}

impl Origin {
    /// A raw datagram from `from`.
    pub fn direct(from: SocketAddr) -> Self {
        Self {
            path: Path::direct(from),
            src: None,
        }
    }

    /// A `RECV` from the relay at `relay` that names `src`.
    pub fn relayed(relay: SocketAddr, src: NodeId) -> Self {
        Self {
            path: Path::relay(relay),
            src: Some(src),
        }
    }

    /// The path it came on.
    pub fn path(&self) -> Path {
        self.path
    }

    /// The `RECV` `src` on a relay path.
    pub fn src(&self) -> Option<NodeId> {
        self.src
    }

    /// The source the limits count (rule 16).
    pub fn source(&self) -> Source {
        match (self.path, self.src) {
            (Path::Relay(relay), Some(src)) => Source::Relay(relay, src),
            (Path::Direct(addr) | Path::Relay(addr), _) => match addr.ip() {
                IpAddr::V4(ip) => Source::V4(ip.octets()),
                IpAddr::V6(ip) => {
                    let o = ip.octets();
                    let (head, _) = o.split_first_chunk::<6>().unwrap_or((&[0; 6], &[]));
                    Source::V6(*head)
                }
            },
        }
    }

    /// What a cookie is bound to (rule 10): the datagram's `ip:port`, or the relay's
    /// `ip:port` and the `RECV` `src`.
    pub(crate) fn cookie_input(&self) -> Vec<u8> {
        let (Path::Direct(addr) | Path::Relay(addr)) = self.path;
        let mut out = Vec::with_capacity(50);
        let ip = match addr.ip() {
            IpAddr::V4(ip) => ip.to_ipv6_mapped().octets(),
            IpAddr::V6(ip) => ip.octets(),
        };
        out.extend_from_slice(&ip);
        out.extend_from_slice(&addr.port().to_be_bytes());
        if let Some(src) = self.src {
            out.extend_from_slice(src.as_bytes());
        }
        out
    }
}
