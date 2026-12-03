//! The sans-IO connection core below `Node`: `NetCore` (registrations, rounds, peer
//! pings, path selection; 10-netcore.md, 13-path-control.md) and the virtual peer
//! addresses (01-transport.md, Paths rules 8–9).

pub(crate) mod link;
pub(crate) mod netcore;
pub(crate) mod vaddr;

use std::net::SocketAddr;

/// Peers one node tracks at most: virtual addresses and `NetCore` peers (01-transport.md,
/// Paths rule 9; proposed). A `RECV` can name any NodeId, so both maps are bounded.
pub const MAX_PEERS: usize = 4_096;

/// Same IP (v4-mapped equals v4) and port.
pub fn same_endpoint(a: SocketAddr, b: SocketAddr) -> bool {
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
            ("vaddr.rs", include_str!("core/vaddr.rs")),
            ("link.rs", include_str!("core/link.rs")),
            ("link/budget.rs", include_str!("core/link/budget.rs")),
            ("link/crypto.rs", include_str!("core/link/crypto.rs")),
            ("link/dial.rs", include_str!("core/link/dial.rs")),
            ("link/entropy.rs", include_str!("core/link/entropy.rs")),
            ("link/inbound.rs", include_str!("core/link/inbound.rs")),
            ("link/noise.rs", include_str!("core/link/noise.rs")),
            ("link/origin.rs", include_str!("core/link/origin.rs")),
            ("link/peers.rs", include_str!("core/link/peers.rs")),
            ("link/regs.rs", include_str!("core/link/regs.rs")),
            ("link/replay.rs", include_str!("core/link/replay.rs")),
            ("link/session.rs", include_str!("core/link/session.rs")),
            ("link/timers.rs", include_str!("core/link/timers.rs")),
            ("netcore.rs", include_str!("core/netcore.rs")),
            ("netcore/relays.rs", include_str!("core/netcore/relays.rs")),
            ("netcore/path.rs", include_str!("core/netcore/path.rs")),
            ("netcore/peer.rs", include_str!("core/netcore/peer.rs")),
            ("netcore/nonce.rs", include_str!("core/netcore/nonce.rs")),
            ("netcore/config.rs", include_str!("core/netcore/config.rs")),
            (
                "netcore/inspect.rs",
                include_str!("core/netcore/inspect.rs"),
            ),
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
