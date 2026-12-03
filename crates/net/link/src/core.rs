//! The sans-IO connection core below `Node`: `LinkCore` (registrations, sessions, link
//! peers and their `PeerAddr`s, pings; 15-link.md, 16-link-handshake.md) and the relay
//! registration state.

pub(crate) mod link;
pub(crate) mod relay;

use std::net::SocketAddr;

/// Peers one node tracks at most: link peers and their `PeerAddr`s (01-transport.md, Paths
/// rule 9; proposed). A `RECV` can name any NodeId, so the map is bounded.
pub const MAX_PEERS: usize = 4_096;

/// The kind of a UDP send error (10-netcore.md › Events in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailKind {
    /// `ENETUNREACH`, `EHOSTUNREACH`, `EADDRNOTAVAIL`, `ENETDOWN`: the interface is gone.
    Unreachable,
    /// Anything else, for example `ENOBUFS`.
    Other,
}

impl FailKind {
    /// The kind of an I/O error.
    pub fn of(kind: std::io::ErrorKind) -> Self {
        use std::io::ErrorKind as K;
        match kind {
            K::NetworkUnreachable | K::HostUnreachable | K::AddrNotAvailable | K::NetworkDown => {
                Self::Unreachable
            }
            _ => Self::Other,
        }
    }
}

/// Same IP (v4-mapped equals v4) and port.
pub(crate) fn same_endpoint(a: SocketAddr, b: SocketAddr) -> bool {
    a.ip().to_canonical() == b.ip().to_canonical() && a.port() == b.port()
}

#[cfg(test)]
mod tests {
    /// The `core` module imports no async runtime, QUIC, socket or clock (15-link.md › Edges).
    /// Paths, not words: comments may name what the core stands under.
    #[test]
    fn core_has_no_io_imports() {
        let sources = [
            ("core.rs", include_str!("core.rs")),
            ("link.rs", include_str!("core/link.rs")),
            ("link/dial.rs", include_str!("core/link/dial.rs")),
            ("link/direct.rs", include_str!("core/link/direct.rs")),
            ("link/home.rs", include_str!("core/link/home.rs")),
            ("link/inbound.rs", include_str!("core/link/inbound.rs")),
            ("link/peers.rs", include_str!("core/link/peers.rs")),
            ("link/ping.rs", include_str!("core/link/ping.rs")),
            ("link/punch.rs", include_str!("core/link/punch.rs")),
            ("link/regs.rs", include_str!("core/link/regs.rs")),
            ("link/select.rs", include_str!("core/link/select.rs")),
            ("link/timers.rs", include_str!("core/link/timers.rs")),
            ("link/views.rs", include_str!("core/link/views.rs")),
            ("relay.rs", include_str!("core/relay.rs")),
        ];
        let banned = [
            concat!("to", "kio::"),
            concat!("qu", "inn::"),
            concat!("qu", "inn_proto"),
            concat!("Udp", "Socket"),
            concat!("Instant", "::now"),
            concat!("SystemTime", "::now"),
        ];
        for (file, src) in sources {
            for word in banned {
                assert!(!src.contains(word), "case={file}: names {word}");
            }
        }
    }
}
