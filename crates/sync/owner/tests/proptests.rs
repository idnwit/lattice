//! Fixed-seed proptests for the owner journal and resume invariants of
//! `docs/specs/core/04-sync-resume.md`.
#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use lattice_sync_owner::{
    ChannelId, JOURNAL_BYTES, JOURNAL_LEN, MemoryJournal, Owner, OwnerInput, OwnerOutput,
    StreamSpec,
};
use lattice_sync_state::{
    Batch, DeltaOp, Node, Op, Path, Registry, apply_batch, decode_batch, decode_node,
};
use lattice_sync_wire::SyncMessage;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn fixed_cases(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_0088),
        ..ProptestConfig::default()
    }
}

fn batch(key: &str, text: &str) -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set(key, Node::string(text)),
    )])
}

fn owner_with_batches(batches: &[Batch]) -> Owner {
    let mut owner = Owner::new();
    owner
        .register_stream(StreamSpec::memory(
            "/prop",
            11,
            1,
            Node::Map(Default::default()),
            Registry::new(),
        ))
        .expect("test registration is valid");
    for batch in batches {
        owner
            .apply("/prop", batch)
            .expect("generated batches are valid");
    }
    owner
}

fn drain(owner: &mut Owner) -> Vec<OwnerOutput> {
    let mut out = Vec::new();
    while let Some((_, output)) = owner.poll_outbound() {
        out.push(output);
    }
    out
}

proptest! {
    #![proptest_config(fixed_cases(96))]

    /// INV-SP-4: journal-resume deltas produce the same canonical state as
    /// the snapshot path.
    #[test]
    fn journal_resume_equivalence(
        entries in prop::collection::vec(("[a-z]{1,4}", "[a-z]{0,24}"), 1..32),
        watermark in 1..32_usize,
    ) {
        let batches = entries
            .iter()
            .map(|(key, text)| batch(key, text))
            .collect::<Vec<_>>();
        prop_assume!(watermark <= batches.len());
        let mut owner = owner_with_batches(&batches);
        let registry = Registry::new();

        let mut resumed = Node::Map(Default::default());
        for earlier in &batches[..watermark] {
            apply_batch(&mut resumed, earlier, &registry).expect("prefix applies");
        }
        owner.open_channel(ChannelId::new(1));
        owner
            .handle(
                ChannelId::new(1),
                OwnerInput::Message(SyncMessage::Hello {
                    stream: "/prop".to_owned(),
                    incarnation: 11,
                    schema_version: 1,
                    last_seq: watermark as u64,
                }),
            )
            .expect("hello is valid");
        let outputs = drain(&mut owner);
        for (expected_seq, output) in (watermark as u64 + 1..).zip(outputs) {
            let OwnerOutput::Message(SyncMessage::Delta { seq, ops }) = output else {
                panic!("covered journal resume emits deltas only");
            };
            prop_assert_eq!(seq, expected_seq);
            let batch = decode_batch(&ops, &registry).expect("owner emits canonical batches");
            apply_batch(&mut resumed, &batch, &registry).expect("journal delta applies");
        }

        owner.open_channel(ChannelId::new(2));
        owner
            .handle(
                ChannelId::new(2),
                OwnerInput::Message(SyncMessage::Hello {
                    stream: "/prop".to_owned(),
                    incarnation: 0,
                    schema_version: 1,
                    last_seq: 0,
                }),
            )
            .expect("hello is valid");
        let snapshot = drain(&mut owner)
            .into_iter()
            .next()
            .expect("snapshot path emits one snapshot");
        let OwnerOutput::Message(SyncMessage::Snapshot { payload, .. }) = snapshot else {
            panic!("last_seq zero emits a snapshot");
        };
        let snapshot_state = decode_node(&payload, &registry).expect("snapshot decodes");
        prop_assert_eq!(resumed, snapshot_state);
    }

    /// INV-SP-7: every append leaves the journal contiguous and within both
    /// count and byte bounds.
    #[test]
    fn journal_eviction_invariants(
        sizes in prop::collection::vec(0..8192_usize, 1..1100),
    ) {
        let mut journal = MemoryJournal::new();
        for (index, size) in sizes.iter().enumerate() {
            let seq = index as u64 + 1;
            let ops = vec![7_u8; *size];
            journal.try_append(seq, &ops).expect("test appends contiguously");
            prop_assert!(journal.len() <= JOURNAL_LEN);
            prop_assert!(journal.bytes() <= JOURNAL_BYTES);
            match (journal.oldest(), journal.newest()) {
                (Some(oldest), Some(newest)) => {
                    prop_assert_eq!(newest - oldest + 1, journal.len() as u64);
                }
                (None, None) => prop_assert_eq!(journal.len(), 0),
                _ => prop_assert!(false, "journal endpoints disagree"),
            }
        }
    }
}

#[test]
fn one_oversized_delta_may_empty_the_journal() {
    let mut journal = MemoryJournal::new();
    let oversized = vec![1_u8; JOURNAL_BYTES + 1];
    journal
        .try_append(1, &oversized)
        .expect("first append is contiguous");
    assert!(journal.is_empty(), "SP-103 empty-journal fallback case");
    assert_eq!(journal.bytes(), 0);
}
