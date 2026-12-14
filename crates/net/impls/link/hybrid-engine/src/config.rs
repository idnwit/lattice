use std::net::SocketAddr;
use std::time::Duration;

/// Configuration of one node-wide hybrid engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HybridConfig {
    /// Relay endpoint used by the walking skeleton.
    pub relay: SocketAddr,
}

/// Ping cadence per chain per peer (CX-6). One ping doubles as NAT keepalive
/// and hole-punch probe; no separate probe type exists.
pub(crate) const PING_INTERVAL: Duration = Duration::from_millis(1_000);

/// A direct chain goes down when no authenticated pong or other authenticated
/// control traffic arrived for this long (CX-23); also the age after which an
/// unanswered ping counts as missed.
pub(crate) const PONG_TIMEOUT: Duration = Duration::from_millis(5_000);

/// Smoothed RTT is the minimum of the last this many samples (CX-21).
pub(crate) const RTT_SAMPLES: usize = 8;

/// A path switch requires the candidate to beat the selected chain's smoothed
/// RTT by more than this margin (CX-21).
pub(crate) const RTT_MARGIN: Duration = Duration::from_millis(20);

/// A path switch additionally requires this much time since the last switch
/// (CX-21).
pub(crate) const SWITCH_HOLDDOWN: Duration = Duration::from_millis(5_000);

/// Traffic confirmed within this window counts as flowing for stall detection
/// and keeps a confirmed peer fresh.
pub(crate) const FRESH_WINDOW: Duration = Duration::from_millis(3_000);

/// Consecutive missed pongs on the selected chain beyond this count stall the
/// peer while other traffic flows and the chain is not dead.
pub(crate) const STALL_THRESHOLD: u32 = 3;

/// A peer with no confirmed traffic for this long is lost.
pub(crate) const LOST_TIMEOUT: Duration = Duration::from_millis(15_000);

/// An installed session stops blocking a fresh initiation once no
/// authenticated control record has arrived for this long (CX-69). Sized at
/// the direct-down timeout: a rebooted peer that forgot its keys is
/// re-established after one silence of this length instead of only after
/// `LOST_TIMEOUT`. Admission only — peer-state presentation is unaffected.
pub(crate) const SESSION_STALE: Duration = PONG_TIMEOUT;
