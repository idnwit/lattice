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
enum Confirms {
    /// One right before the first QUIC datagram, and one `CONFIRM_AGAIN` after it.
    BeforeQuic,
    /// The last one, due then.
    Again(Duration),
    /// None owed.
    Done,
}

/// The initiator's last `CONFIRM` follows the one before its first QUIC datagram (rule 20).
const CONFIRM_AGAIN: Duration = Duration::from_millis(50);

/// What a `DATA` that opened carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// The first record of a half-open session: it confirmed the session now (rule 20).
    Confirmed(LinkRecord),
    /// A record of a confirmed session.
    Record(LinkRecord),
}

/// A session: half-open on the responder until its first `DATA` (rule 20).
pub struct Session {
    node: NodeId,
    remote: SessionIndex,
    keys: StatelessTransportState,
    role: Role,
    initiator: [u8; 32],
    born: Duration,
    born_wall: u64,
    confirmed: Option<Duration>,
    path: Path,
    source: Source,
    heard: Duration,
    hello: Option<Hello>,
    confirms: Confirms,
    next: u64,
    window: Replay,
}

/// What a new session starts from: a handshake's keys, its peer, and where it ran.
pub struct Born {
    node: NodeId,
    remote: SessionIndex,
    keys: StatelessTransportState,
    role: Role,
    initiator: [u8; 32],
    path: Path,
    source: Source,
    hello: Option<Hello>,
}

impl Born {
    /// The initiator's session with `node`, whose index is `remote`, after its `RESP`; `own`
    /// is our static key.
    pub fn initiator(
        node: NodeId,
        remote: SessionIndex,
        keys: StatelessTransportState,
        own: [u8; 32],
        path: Path,
        source: Source,
    ) -> Self {
        Self {
            node,
            remote,
            keys,
            role: Role::Initiator,
            initiator: own,
            path,
            source,
            hello: None,
        }
    }

    /// The responder's half-open session for the `INIT` of `hello`, whose static key is
    /// `initiator` and index `remote`.
    pub fn responder(
        hello: Hello,
        remote: SessionIndex,
        keys: StatelessTransportState,
        initiator: [u8; 32],
        path: Path,
        source: Source,
    ) -> Self {
        Self {
            node: hello.node(),
            remote,
            keys,
            role: Role::Responder,
            initiator,
            path,
            source,
            hello: Some(hello),
        }
    }
}

impl Session {
    /// A session born at `now` (monotonic) and `wall` (UNIX ms). The initiator's is
    /// confirmed at once; the responder's on its first `DATA`.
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

    /// The peer.
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The peer's session index, what our `DATA` names.
    pub fn remote(&self) -> SessionIndex {
        self.remote
    }

    /// Who started it.
    pub fn role(&self) -> Role {
        self.role
    }

    /// The initiator's static key: crossing sessions converge on the lower (rule 21).
    pub fn initiator(&self) -> &[u8; 32] {
        &self.initiator
    }

    /// When its handshake ran, monotonic.
    pub fn born(&self) -> Duration {
        self.born
    }

    /// When its handshake ran, wall clock in UNIX ms (rule 26).
    pub fn born_wall(&self) -> u64 {
        self.born_wall
    }

    /// When it was confirmed; `None` while half-open.
    pub fn confirmed(&self) -> Option<Duration> {
        self.confirmed
    }

    /// The path it runs on.
    pub fn path(&self) -> Path {
        self.path
    }

    /// The DoS source of its handshake (rule 16).
    pub fn source(&self) -> Source {
        self.source
    }

    /// When the last record from the peer came (rule 25).
    pub fn heard(&self) -> Duration {
        self.heard
    }

    /// The responder's copy of the `INIT` payload (rule 18).
    pub fn hello(&self) -> Option<Hello> {
        self.hello
    }

    /// When the initiator's last `CONFIRM` is due, if one is owed at a time (rule 20).
    pub fn confirm_at(&self) -> Option<Duration> {
        match self.confirms {
            Confirms::Again(at) => Some(at),
            Confirms::BeforeQuic | Confirms::Done => None,
        }
    }

    /// The `CONFIRM` owed right before the first QUIC datagram, once (rule 20); the last
    /// one is then due 50 ms after `now`.
    pub fn confirm_before_quic(&mut self, now: Duration) -> Option<Vec<u8>> {
        if self.confirms != Confirms::BeforeQuic {
            return None;
        }
        self.confirms = Confirms::Again(now.saturating_add(CONFIRM_AGAIN));
        self.seal(&LinkRecord::Confirm)
    }

    /// The initiator's last `CONFIRM`, once it is due (rule 20).
    pub fn confirm_due(&mut self, now: Duration) -> Option<Vec<u8>> {
        let at = self.confirm_at()?;
        if now < at {
            return None;
        }
        self.confirms = Confirms::Done;
        self.seal(&LinkRecord::Confirm)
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
    /// only when it decrypts; the first one confirms a half-open session (rule 20).
    pub fn open(&mut self, data: &LinkData<'_>, now: Duration) -> Option<Opened> {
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
        let record = LinkRecord::decode(plain.get(..n)?)?;
        if self.confirmed.is_some() {
            return Some(Opened::Record(record));
        }
        self.confirmed = Some(now);
        Some(Opened::Confirmed(record))
    }
}
