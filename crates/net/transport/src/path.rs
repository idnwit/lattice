//! What a connection's path looks like from above L1 (01-transport.md, Paths). The path
//! selector itself is `select` in `lattice-quic`'s `NetCore` (13-path-control.md, D58).

use std::fmt;
use std::time::Duration;

/// Which path carries packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// Via the relay (`SEND` / `RECV`).
    Relay,
    /// Straight to the peer's address.
    Direct,
}

/// Path and RTT, as shown in the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathInfo {
    kind: PathKind,
    rtt: Duration,
}

impl PathInfo {
    /// A path of `kind` with `rtt`.
    pub fn new(kind: PathKind, rtt: Duration) -> Self {
        Self { kind, rtt }
    }

    /// The active path.
    pub fn kind(&self) -> PathKind {
        self.kind
    }

    /// The RTT from peer pings: the min of the current path's last 3 samples
    /// (13-path-control.md, rule 16).
    pub fn rtt(&self) -> Duration {
        self.rtt
    }
}

impl fmt::Display for PathInfo {
    /// `direct · 18ms` / `relay · 64ms` (components.md, Worker card).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            PathKind::Relay => "relay",
            PathKind::Direct => "direct",
        };
        write!(f, "{kind} · {}ms", self.rtt.as_millis())
    }
}

/// One connection's link as the deck shows it: path, RTT and health (D55;
/// 10-netcore.md › Contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkStatus {
    path: PathInfo,
    healthy: bool,
}

impl LinkStatus {
    /// A link on `path`; `healthy: false` while its peer is stalled.
    pub fn new(path: PathInfo, healthy: bool) -> Self {
        Self { path, healthy }
    }

    /// The active path and its RTT.
    pub fn path(&self) -> PathInfo {
        self.path
    }

    /// False while the peer is stalled (specs/core/01-connectivity.md, FR7); the connection lives.
    pub fn healthy(&self) -> bool {
        self.healthy
    }
}
