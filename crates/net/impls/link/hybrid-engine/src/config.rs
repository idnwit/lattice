use std::net::SocketAddr;

/// Configuration of one node-wide hybrid engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HybridConfig {
    /// Relay endpoint used by the walking skeleton.
    pub relay: SocketAddr,
}
