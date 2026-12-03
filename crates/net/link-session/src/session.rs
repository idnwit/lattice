//! One link session: its keys, counters and replay window, and its age (16-link-handshake.md,
//! rules 12, 19–21, 24–25).

use crate::noise::Hello;
use crate::origin::{Path, Source};
use crate::replay::Replay;
use lattice_key::NodeId;
use lattice_relay_proto::{AEAD_TAG_LEN, LinkData, LinkMsg, LinkRecord, SessionIndex};
use snow::StatelessTransportState;
use std::time::Duration;

/// Who started a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// It sent the `INIT`.
    Initiator,
    /// It answered with the `RESP`.
    Responder,
}

/// The `CONFIRM`s an initiator still owes (rule 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirms {
    /// One right before the first QUIC datagram, and one 50 ms after it.
    BeforeQuic,
    /// The last one, due then.
    Again(Duration),
    /// None owed.
    Done,
}

/// A session: half-open on the responder until its first `DATA` (rule 20).
pub struct Session {
    /// The peer.
    pub node: NodeId,
    /// The peer's session index, what our `DATA` names.
    pub remote: SessionIndex,
    keys: StatelessTransportState,
    /// Who started it.
    pub role: Role,
    /// The initiator's static key: crossing sessions converge on the lower (rule 21).
    pub initiator: [u8; 32],
    /// When its handshake ran, monotonic and wall (UNIX ms; rule 26).
    pub born: Duration,
    /// The wall clock then, UNIX ms.
    pub born_wall: u64,
    /// When it was confirmed; `None` while half-open.
    pub confirmed: Option<Duration>,
    /// The path it runs on.
    pub path: Path,
    /// The DoS source of its handshake (rule 16).
    pub source: Source,
    /// The last record from the peer (rule 25).
    pub heard: Duration,
    /// The responder's copy of the `INIT` payload, stored at confirmation (rule 18).
    pub hello: Option<Hello>,
    /// The `CONFIRM`s still owed.
    pub confirms: Confirms,
    next: u64,
    window: Replay,
}

/// What a new session starts from.
pub struct Born {
    /// The peer.
    pub node: NodeId,
    /// The peer's session index.
    pub remote: SessionIndex,
    /// The keys the handshake split.
    pub keys: StatelessTransportState,
    /// Who started it.
    pub role: Role,
    /// The initiator's static key.
    pub initiator: [u8; 32],
    /// The path its handshake ran on.
    pub path: Path,
    /// The DoS source of its handshake.
    pub source: Source,
    /// The `INIT` payload, kept by the responder.
    pub hello: Option<Hello>,
}

impl Session {
    /// A session born at `now` (monotonic) and `wall` (UNIX ms).
    pub fn new(born: Born, now: Duration, wall: u64) -> Self {
        let initiator = born.role == Role::Initiator;
        Self {
            node: born.node,
            remote: born.remote,
            keys: born.keys,
            role: born.role,
            initiator: born.initiator,
            born: now,
            born_wall: wall,
            confirmed: initiator.then_some(now),
            path: born.path,
            source: born.source,
            heard: now,
            hello: born.hello,
            confirms: if initiator {
                Confirms::BeforeQuic
            } else {
                Confirms::Done
            },
            next: 0,
            window: Replay::default(),
        }
    }

    /// The age of its keys.
    pub fn age(&self, now: Duration) -> Duration {
        now.saturating_sub(self.born)
    }

    /// A `DATA` with `record`, sealed under the next counter (rule 12). `None` once the
    /// counters run out.
    pub fn seal(&mut self, record: &LinkRecord) -> Option<Vec<u8>> {
        let counter = self.next;
        if counter == u64::MAX {
            return None;
        }
        self.next = counter.saturating_add(1);
        let mut plain = Vec::new();
        record.encode(&mut plain);
        let mut sealed = vec![0; plain.len().checked_add(AEAD_TAG_LEN)?];
        let n = self.keys.write_message(counter, &plain, &mut sealed).ok()?;
        let data = LinkData::try_new(self.remote, counter, sealed.get(..n)?)?;
        let mut out = Vec::new();
        LinkMsg::Data(data).encode(&mut out);
        Some(out)
    }

    /// The record of a `DATA` for this session, once per counter (rules 12, 21). Records it
    /// only when it decrypts.
    pub fn open(&mut self, data: &LinkData<'_>, now: Duration) -> Option<LinkRecord> {
        let counter = data.counter();
        if !self.window.fresh(counter) {
            return None;
        }
        let mut plain = vec![0; data.sealed().len()];
        let n = self
            .keys
            .read_message(counter, data.sealed(), &mut plain)
            .ok()?;
        self.window.mark(counter);
        self.heard = now;
        LinkRecord::decode(plain.get(..n)?)
    }
}
