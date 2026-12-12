//! INV-SP-6 of `docs/specs/core/04-sync-resume.md`: a desynced replica
//! reconverges to exact owner state after resync. Sans-IO harness driving the
//! replica engine against a deterministic model owner — an authoritative
//! state oracle plus a journal — through the canonical wire codec, with exact
//! control over delivery order and drops.
//!
//! The crate graph forbids a replica→owner edge even in test scope
//! (`crates/sync/brickie.toml`), so the counterpart here is a model built on
//! `lattice-sync-state` apply and encoding, the same primitives the owner
//! engine uses. Cross-engine wiring against the real owner belongs to the
//! planned `channel` brick.
#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use std::collections::{BTreeMap, VecDeque};

use lattice_sync_replica::{Phase, Replica, ReplicaConfig, ReplicaInput, ReplicaOutput};
use lattice_sync_state::{
    Batch, DeltaOp, Node, Op, Path, Registry, apply_batch, encode_batch, encode_node,
};
use lattice_sync_wire::{SyncMessage, decode_message, encode_message};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const INCARNATION: u64 = 7;

/// Deterministic model owner: authoritative state, tip, and a complete
/// journal of canonical encoded batches, answering `hello` and `resync`
/// exactly as `docs/specs/core/04-sync-resume.md` prescribes.
struct ModelOwner {
    state: Node,
    tip: u64,
    journal: BTreeMap<u64, Vec<u8>>,
}

impl ModelOwner {
    fn new() -> Self {
        Self {
            state: Node::Map(Default::default()),
            tip: 0,
            journal: BTreeMap::new(),
        }
    }

    fn apply(&mut self, batch: &Batch) {
        apply_batch(&mut self.state, batch, &Registry::new()).expect("generated batches are valid");
        self.tip += 1;
        self.journal.insert(self.tip, encode_batch(batch));
    }

    fn snapshot_frame(&self) -> Vec<u8> {
        encode_message(&SyncMessage::Snapshot {
            seq: self.tip,
            incarnation: INCARNATION,
            payload: encode_node(&self.state),
        })
    }

    fn delta_frame(&self, seq: u64) -> Vec<u8> {
        encode_message(&SyncMessage::Delta {
            seq,
            ops: self.journal.get(&seq).expect("journal covers seq").clone(),
        })
    }

    /// The owner hello response table of the resume spec: journal-covered
    /// resume serves missing deltas only; everything else falls back to a
    /// snapshot at the tip.
    fn hello_frames(&self, incarnation: u64, last_seq: u64) -> Vec<Vec<u8>> {
        let covered = incarnation == INCARNATION
            && last_seq > 0
            && last_seq <= self.tip
            && (last_seq + 1..=self.tip).all(|seq| self.journal.contains_key(&seq));
        if covered {
            return (last_seq + 1..=self.tip)
                .map(|seq| self.delta_frame(seq))
                .collect();
        }
        if incarnation == INCARNATION && last_seq == self.tip && last_seq > 0 {
            return Vec::new();
        }
        vec![self.snapshot_frame()]
    }
}

fn replica() -> Replica {
    Replica::new(ReplicaConfig {
        stream: "/main".to_owned(),
        schema_version: 1,
        registry: Registry::new(),
    })
    .expect("test config is valid")
}

fn batch(key: &str, text: &str) -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set(key, Node::string(text)),
    )])
}

/// Routes every replica output into owner-answered frames appended to
/// `inbox`. Outputs no owner can answer — the replica never emits snapshots
/// or deltas, and these scenarios never reset or fail — land in `terminal`
/// for the driving test to assert on.
fn collect(
    replica: &mut Replica,
    owner: &ModelOwner,
    inbox: &mut VecDeque<Vec<u8>>,
    terminal: &mut Vec<ReplicaOutput>,
) {
    while let Some(output) = replica.poll_output() {
        match output {
            ReplicaOutput::Send(SyncMessage::Hello {
                incarnation,
                last_seq,
                ..
            }) => inbox.extend(owner.hello_frames(incarnation, last_seq)),
            ReplicaOutput::Send(SyncMessage::Resync) => inbox.push_back(owner.snapshot_frame()),
            terminal_output => terminal.push(terminal_output),
        }
    }
}

/// Delivers every queued frame in order, answering replica outputs as they
/// surface, until both quiesce.
fn deliver(
    replica: &mut Replica,
    owner: &ModelOwner,
    inbox: &mut VecDeque<Vec<u8>>,
    terminal: &mut Vec<ReplicaOutput>,
) {
    while let Some(bytes) = inbox.pop_front() {
        decode_message(&bytes).expect("harness frames are canonical");
        replica.handle(ReplicaInput::Frame(bytes));
        collect(replica, owner, inbox, terminal);
    }
    assert!(
        terminal.is_empty(),
        "scenario produced terminal outputs: {terminal:?}"
    );
}

fn subscribe(replica: &mut Replica, owner: &ModelOwner, inbox: &mut VecDeque<Vec<u8>>) {
    let mut terminal = Vec::new();
    replica.handle(ReplicaInput::ChannelOpened);
    collect(replica, owner, inbox, &mut terminal);
    deliver(replica, owner, inbox, &mut terminal);
    assert_eq!(replica.phase(), Phase::Live);
}

#[test]
fn resync_converges() {
    let mut owner = ModelOwner::new();
    let mut replica = replica();
    let mut inbox = VecDeque::new();
    subscribe(&mut replica, &owner, &mut inbox);

    let mut frames = Vec::new();
    for (index, text) in ["one", "two", "three", "four"].iter().enumerate() {
        owner.apply(&batch(&format!("k{index}"), text));
        frames.push(owner.delta_frame(owner.tip));
    }
    // Drop delta 2: delivering 1, 3, 4 produces a gap at the replica.
    inbox.extend(
        frames.into_iter().filter(|bytes| {
            !matches!(decode_message(bytes), Ok(SyncMessage::Delta { seq: 2, .. }))
        }),
    );
    let mut terminal = Vec::new();
    deliver(&mut replica, &owner, &mut inbox, &mut terminal);

    assert_eq!(replica.phase(), Phase::Live);
    assert_eq!(
        replica.state(),
        Some(&owner.state),
        "INV-SP-6: exact owner state after resync"
    );
    assert_eq!(replica.watermark(), owner.tip);
    assert_eq!(replica.incarnation(), INCARNATION);
}

fn fixed_cases(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_0065),
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(fixed_cases(64))]

    /// INV-SP-6 under randomized batch content, count, and drop position:
    /// whatever contiguous prefix the replica applied before the gap, the
    /// resync snapshot reconverges it to the exact owner state.
    #[test]
    fn resync_converges_under_randomized_history(
        entries in prop::collection::vec(("[a-z]{1,3}", "[a-z]{0,16}"), 2..24),
        drop_offset in 0..24_usize,
    ) {
        let mut owner = ModelOwner::new();
        let mut replica = replica();
        let mut inbox = VecDeque::new();
        subscribe(&mut replica, &owner, &mut inbox);

        let mut frames = Vec::new();
        for (index, (key, text)) in entries.iter().enumerate() {
            owner.apply(&batch(&format!("{key}{index}"), text));
            frames.push(owner.delta_frame(owner.tip));
        }
        // Dropping the final delta is undetectable — no later frame reveals
        // the hole — and the replica is not desynced, just behind; INV-SP-6
        // concerns detected desync, so the drop must precede the tip.
        let drop_seq = 1 + (drop_offset as u64 % (owner.tip - 1));
        inbox.extend(frames.into_iter().filter(|bytes| {
            !matches!(decode_message(bytes), Ok(SyncMessage::Delta { seq, .. }) if seq == drop_seq)
        }));
        let mut terminal = Vec::new();
        deliver(&mut replica, &owner, &mut inbox, &mut terminal);

        prop_assert_eq!(replica.phase(), Phase::Live);
        prop_assert_eq!(replica.state(), Some(&owner.state));
        prop_assert_eq!(replica.watermark(), owner.tip);
    }

    /// SP-13 and SP-72 end to end: a reconnecting replica whose watermark
    /// the journal covers receives only missing deltas — never a snapshot —
    /// and converges exactly.
    #[test]
    fn journal_resume_converges_without_snapshot(
        entries in prop::collection::vec(("[a-z]{1,3}", "[a-z]{0,16}"), 1..24),
        extra in prop::collection::vec(("[a-z]{1,3}", "[a-z]{0,16}"), 1..8),
    ) {
        let mut owner = ModelOwner::new();
        let mut replica = replica();
        let mut inbox = VecDeque::new();
        subscribe(&mut replica, &owner, &mut inbox);
        for (index, (key, text)) in entries.iter().enumerate() {
            owner.apply(&batch(&format!("{key}{index}"), text));
            inbox.push_back(owner.delta_frame(owner.tip));
        }
        let mut terminal = Vec::new();
        deliver(&mut replica, &owner, &mut inbox, &mut terminal);
        prop_assert_eq!(replica.state(), Some(&owner.state));

        let point = replica.resume_point();
        let retained = replica.state().expect("confirmed state").clone();
        replica.handle(ReplicaInput::ChannelClosed);

        // Deltas emitted while no channel is open never reach the replica.
        for (index, (key, text)) in extra.iter().enumerate() {
            owner.apply(&batch(&format!("x{key}{index}"), text));
        }

        let mut resumed = Replica::with_confirmed(
            ReplicaConfig {
                stream: "/main".to_owned(),
                schema_version: 1,
                registry: Registry::new(),
            },
            retained,
            point.incarnation,
            point.watermark,
        )
        .expect("retained state is valid confirmed input");
        let mut inbox = VecDeque::new();
        resumed.handle(ReplicaInput::ChannelOpened);
        let mut terminal = Vec::new();
        collect(&mut resumed, &owner, &mut inbox, &mut terminal);
        for bytes in &inbox {
            prop_assert!(
                matches!(decode_message(bytes), Ok(SyncMessage::Delta { .. })),
                "journal-covered resume serves deltas only, no snapshot"
            );
        }
        deliver(&mut resumed, &owner, &mut inbox, &mut terminal);
        prop_assert_eq!(resumed.phase(), Phase::Live);
        prop_assert_eq!(resumed.state(), Some(&owner.state));
        prop_assert_eq!(resumed.watermark(), owner.tip);
    }
}
