//! The handshake budget and its shares, the per-source limits, and the cookies that prove a
//! source (16-link-handshake.md, rules 10, 14–17, 22).

use crate::crypto::mac;
use crate::entropy::Draw;
use crate::origin::{Origin, Source};
use lattice_key::NodeId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;
use zeroize::Zeroizing;

/// `INIT`s per second node-wide (rule 14): the three shares below.
const HANDSHAKES: u32 = 128;
const _: () = assert!(TRUSTED_SHARE + PROVEN_SHARE + OPEN_SHARE == HANDSHAKES);
/// Tagged `INIT`s of trusted NodeIds per second (rule 14).
const TRUSTED_SHARE: u32 = 32;
/// `INIT`s with a valid `mac2` per second, fair across sources (rule 14).
const PROVEN_SHARE: u32 = 64;
/// Any other `INIT`s per second (rule 14). Once it is used up, the node is under load.
const OPEN_SHARE: u32 = 32;
/// Trusted-share `INIT`s per second per trusted NodeId (rule 14).
const TRUSTED_PER_NODE: u32 = 4;
/// Ephemerals of tagged `INIT`s remembered as replays (rule 14).
const TAGGED_EPHEMERALS: usize = 1_024;
/// `INIT`s per second per source, counted only under load (rule 16).
const SOURCE_INITS: u32 = 8;
/// Sources tracked, least recently used evicted (rule 16).
const MAX_SOURCES: usize = 4_096;
/// `UNKNOWN_INDEX` per second per source and node-wide (rule 22).
const UNKNOWN_INDEX_PER_SOURCE: u32 = 1;
const UNKNOWN_INDEX_NODE: u32 = 64;
/// The cookie secret is replaced this often (rule 10).
const COOKIE_SECRET_LIFE: Duration = Duration::from_secs(120);
/// Rates count in one-second windows.
const WINDOW: Duration = Duration::from_secs(1);

/// One source's counts in the current window.
#[derive(Debug, Default)]
struct Use {
    window: u64,
    proven: u32,
    /// Its proven quota, fixed at its first proven `INIT` of the window.
    quota: u32,
    unknown_index: u32,
    last: Duration,
}

/// Rules 14–17 and 22.
#[derive(Debug, Default)]
pub struct Budget {
    window: u64,
    trusted: u32,
    proven: u32,
    open: u32,
    per_node: BTreeMap<NodeId, u32>,
    sources: BTreeMap<Source, Use>,
    /// Sources that took the proven share in the previous and the current window.
    proven_prev: u32,
    proven_cur: u32,
    ephemerals: VecDeque<[u8; 32]>,
    ephemeral_set: BTreeSet<[u8; 32]>,
    unknown_index: u32,
}

impl Budget {
    fn roll(&mut self, now: Duration) {
        let window = now.as_secs().checked_div(WINDOW.as_secs()).unwrap_or(0);
        if window != self.window {
            let gap = window.abs_diff(self.window);
            self.window = window;
            self.proven_prev = if gap == 1 { self.proven_cur } else { 0 };
            (self.trusted, self.proven, self.open, self.proven_cur) = (0, 0, 0, 0);
            self.unknown_index = 0;
            self.per_node.clear();
        }
    }

    /// Takes the open share while it lasts (rule 14). Once it is gone, the node is under
    /// load for the rest of the window.
    pub fn take_open(&mut self, now: Duration) -> bool {
        self.roll(now);
        if self.open >= OPEN_SHARE {
            return false;
        }
        self.open = self.open.saturating_add(1);
        true
    }

    /// Rule 14: whether an `ephemeral` already marked a tagged `INIT`; remembers it.
    pub fn replayed_tag(&mut self, ephemeral: &[u8; 32]) -> bool {
        if !self.ephemeral_set.insert(*ephemeral) {
            return true;
        }
        self.ephemerals.push_back(*ephemeral);
        if self.ephemerals.len() > TAGGED_EPHEMERALS
            && let Some(old) = self.ephemerals.pop_front()
        {
            self.ephemeral_set.remove(&old);
        }
        false
    }

    /// The trusted share for a tagged `INIT` of `node` (rule 14).
    pub fn take_trusted(&mut self, now: Duration, node: NodeId) -> bool {
        self.roll(now);
        let used = self.per_node.entry(node).or_default();
        if *used >= TRUSTED_PER_NODE || self.trusted >= TRUSTED_SHARE {
            return false;
        }
        *used = used.saturating_add(1);
        self.trusted = self.trusted.saturating_add(1);
        true
    }

    /// The proven share for `source` (rules 14, 16, 17). Fair queuing by quota: a source
    /// gets at most `PROVEN_SHARE / n`, `n` the sources that asked for the share in the
    /// previous window or so far in this one, itself included; at most [`SOURCE_INITS`].
    /// The quota is fixed at the source's first `INIT` of the window.
    pub fn take_proven(&mut self, now: Duration, source: Source) -> bool {
        self.roll(now);
        let window = self.window;
        let share_left = self.proven < PROVEN_SHARE;
        let fresh = self
            .sources
            .get(&source)
            .is_none_or(|u| u.window != window || u.quota == 0);
        if fresh {
            self.proven_cur = self.proven_cur.saturating_add(1);
        }
        let active = self.proven_prev.max(self.proven_cur);
        let used = self.source_mut(now, source);
        if fresh {
            // Rule 22: the `UNKNOWN_INDEX` count of this window stays.
            if used.window != window {
                used.unknown_index = 0;
            }
            used.window = window;
            used.proven = 0;
            let fair = PROVEN_SHARE.checked_div(active).unwrap_or(PROVEN_SHARE);
            used.quota = fair.clamp(1, SOURCE_INITS);
        }
        if used.proven >= used.quota || !share_left {
            return false;
        }
        used.proven = used.proven.saturating_add(1);
        self.proven = self.proven.saturating_add(1);
        true
    }

    /// Trusted-share `INIT`s taken in the current window (a test view of `lattice-link`).
    pub fn trusted_taken(&self) -> u32 {
        self.trusted
    }

    /// Rule 22: at most one `UNKNOWN_INDEX` per second per source, 64 node-wide.
    pub fn allow_unknown_index(&mut self, now: Duration, source: Source) -> bool {
        self.roll(now);
        if self.unknown_index >= UNKNOWN_INDEX_NODE {
            return false;
        }
        let window = self.window;
        let used = self.source_mut(now, source);
        if used.window != window {
            *used = Use {
                window,
                last: now,
                ..Use::default()
            };
        }
        if used.unknown_index >= UNKNOWN_INDEX_PER_SOURCE {
            return false;
        }
        used.unknown_index = used.unknown_index.saturating_add(1);
        self.unknown_index = self.unknown_index.saturating_add(1);
        true
    }

    /// The counts of `source`; at most [`MAX_SOURCES`] tracked, least recently used evicted.
    fn source_mut(&mut self, now: Duration, source: Source) -> &mut Use {
        if !self.sources.contains_key(&source) && self.sources.len() >= MAX_SOURCES {
            let oldest = self
                .sources
                .iter()
                .min_by_key(|(_, u)| u.last)
                .map(|(s, _)| *s);
            if let Some(oldest) = oldest {
                self.sources.remove(&oldest);
            }
        }
        let used = self.sources.entry(source).or_default();
        used.last = now;
        used
    }
}

/// The responder's cookie secret (rule 10).
pub struct Cookies {
    secret: Zeroizing<[u8; 32]>,
    until: Option<Duration>,
}

impl Default for Cookies {
    fn default() -> Self {
        Self::new()
    }
}

impl Cookies {
    /// No secret yet: the first cookie draws one.
    pub fn new() -> Self {
        Self {
            secret: Zeroizing::new([0; 32]),
            until: None,
        }
    }

    /// The cookie of `origin` now: keyed BLAKE2s-128 of its source address (rule 10). The
    /// secret is drawn again every [`COOKIE_SECRET_LIFE`]. `None` when the OS has no
    /// randomness.
    pub fn cookie(&mut self, now: Duration, draw: &mut Draw, origin: &Origin) -> Option<[u8; 16]> {
        if self.until.is_none_or(|until| now >= until) {
            *self.secret = draw.bytes()?;
            self.until = Some(now.saturating_add(COOKIE_SECRET_LIFE));
        }
        Some(mac(self.secret.as_slice(), &[&origin.cookie_input()]))
    }
}

/// How long an initiator uses a cookie it was given (rule 10).
pub const COOKIE_LIFE: Duration = COOKIE_SECRET_LIFE;

#[cfg(test)]
mod tests;
