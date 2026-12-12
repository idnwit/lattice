use lattice_sync_state::{Batch, DeltaOp, Node, ObjectNode, Op, Path, Registry, encode_batch};
use lattice_sync_wire::SyncMessage;

use crate::{
    ChannelId, JournalStore, MAX_SNAPSHOT_BYTES, MemoryJournal, Owner, OwnerError, OwnerInput,
    OwnerOutput, REPLICA_QUEUE_BYTES, REPLICA_QUEUE_LEN, StreamSpec,
};

fn spec(name: &str, incarnation: u64) -> StreamSpec {
    StreamSpec::memory(
        name,
        incarnation,
        1,
        Node::Map(Default::default()),
        Registry::new(),
    )
}

fn owner() -> Owner {
    let mut owner = Owner::new();
    owner.register_stream(spec("/main", 7)).expect("valid spec");
    owner
}

fn hello(stream: &str, incarnation: u64, schema: u32, last_seq: u64) -> OwnerInput {
    OwnerInput::Message(SyncMessage::Hello {
        stream: stream.to_owned(),
        incarnation,
        schema_version: schema,
        last_seq,
    })
}

fn batch(text: &str) -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set("value", Node::string(text)),
    )])
}

fn drain(owner: &mut Owner) -> Vec<(ChannelId, OwnerOutput)> {
    let mut out = Vec::new();
    while let Some(item) = owner.poll_outbound() {
        out.push(item);
    }
    out
}

fn bind(owner: &mut Owner, channel: u64, last_seq: u64) {
    assert_eq!(ChannelId::new(channel).get(), channel);
    owner.open_channel(ChannelId::new(channel));
    owner
        .handle(ChannelId::new(channel), hello("/main", 7, 1, last_seq))
        .expect("hello accepted");
}

fn only_output(owner: &mut Owner) -> OwnerOutput {
    let out = drain(owner);
    assert_eq!(out.len(), 1, "expected exactly one output");
    out[0].1.clone()
}

fn repeated_large_batch() -> Batch {
    let text = "x".repeat(60_000);
    Batch::new(
        (0..11)
            .map(|_| DeltaOp::new(Path::root(), Op::map_set("value", Node::string(&text))))
            .collect(),
    )
}

fn apply(owner: &mut Owner, text: &str) {
    owner.apply("/main", &batch(text)).expect("valid batch");
}

#[test]
fn hello_last_seq_zero_snapshots_empty_tip_then_live() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    let output = only_output(&mut owner);
    assert_eq!(
        output,
        OwnerOutput::Message(SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![5, 0],
        })
    );
    apply(&mut owner, "live");
    assert_eq!(
        only_output(&mut owner),
        OwnerOutput::Message(SyncMessage::Delta {
            seq: 1,
            ops: encode_batch(&batch("live")),
        })
    );
}

#[test]
fn hello_last_seq_zero_snapshots_at_tip_then_live() {
    let mut owner = owner();
    apply(&mut owner, "one");
    bind(&mut owner, 1, 0);
    let OwnerOutput::Message(SyncMessage::Snapshot {
        seq, incarnation, ..
    }) = only_output(&mut owner)
    else {
        panic!("expected snapshot");
    };
    assert_eq!((seq, incarnation), (1, 7));
    apply(&mut owner, "two");
    let output = only_output(&mut owner);
    assert!(matches!(
        output,
        OwnerOutput::Message(SyncMessage::Delta { seq: 2, .. })
    ));
}

#[test]
fn incarnation_mismatch_uses_snapshot() {
    let mut owner = owner();
    apply(&mut owner, "one");
    owner.open_channel(ChannelId::new(2));
    owner
        .handle(ChannelId::new(2), hello("/main", 99, 1, 1))
        .expect("hello accepted");
    assert!(matches!(
        only_output(&mut owner),
        OwnerOutput::Message(SyncMessage::Snapshot {
            seq: 1,
            incarnation: 7,
            ..
        })
    ));
}

#[test]
fn incarnation_zero_with_nonzero_last_seq_is_mismatch() {
    let mut owner = owner();
    apply(&mut owner, "one");
    owner.open_channel(ChannelId::new(1));
    owner
        .handle(ChannelId::new(1), hello("/main", 0, 1, 1))
        .expect("hello accepted");
    assert!(matches!(
        only_output(&mut owner),
        OwnerOutput::Message(SyncMessage::Snapshot { .. })
    ));
}

#[test]
fn journal_cover_resume_sends_only_missing_deltas() {
    let mut owner = owner();
    apply(&mut owner, "one");
    apply(&mut owner, "two");
    apply(&mut owner, "three");
    bind(&mut owner, 1, 1);
    let out = drain(&mut owner);
    assert_eq!(out.len(), 2);
    assert!(matches!(
        &out[0].1,
        OwnerOutput::Message(SyncMessage::Delta { seq: 2, .. })
    ));
    assert!(matches!(
        &out[1].1,
        OwnerOutput::Message(SyncMessage::Delta { seq: 3, .. })
    ));
}

#[test]
fn last_seq_equal_tip_sends_nothing_then_live() {
    let mut owner = owner();
    apply(&mut owner, "one");
    bind(&mut owner, 1, 1);
    assert_eq!(drain(&mut owner), vec![]);
    apply(&mut owner, "two");
    assert!(matches!(
        only_output(&mut owner),
        OwnerOutput::Message(SyncMessage::Delta { seq: 2, .. })
    ));
}

#[test]
fn last_seq_beyond_tip_uses_snapshot() {
    let mut owner = owner();
    apply(&mut owner, "one");
    bind(&mut owner, 1, 99);
    assert!(matches!(
        only_output(&mut owner),
        OwnerOutput::Message(SyncMessage::Snapshot { seq: 1, .. })
    ));
}

#[test]
fn trimmed_journal_uses_snapshot() {
    let mut owner = owner();
    for _ in 0..8 {
        owner
            .apply("/main", &repeated_large_batch())
            .expect("valid large batch");
    }
    bind(&mut owner, 1, 1);
    assert!(matches!(
        only_output(&mut owner),
        OwnerOutput::Message(SyncMessage::Snapshot { seq: 8, .. })
    ));
}

#[test]
fn poll_outbound_drains_catchup_before_live() {
    let mut owner = owner();
    apply(&mut owner, "one");
    bind(&mut owner, 1, 0);
    apply(&mut owner, "two");
    let out = drain(&mut owner);
    assert!(matches!(
        &out[0].1,
        OwnerOutput::Message(SyncMessage::Snapshot { seq: 1, .. })
    ));
    assert!(matches!(
        &out[1].1,
        OwnerOutput::Message(SyncMessage::Delta { seq: 2, .. })
    ));
    assert_eq!(out.len(), 2);
}

#[test]
fn unknown_stream_resets_channel() {
    let mut owner = owner();
    owner.open_channel(ChannelId::new(1));
    owner
        .handle(ChannelId::new(1), hello("/missing", 0, 1, 0))
        .expect("peer violation is reset");
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn invalid_stream_name_resets_channel() {
    let mut owner = owner();
    owner.open_channel(ChannelId::new(1));
    owner
        .handle(ChannelId::new(1), hello("Main", 0, 1, 0))
        .expect("peer violation is reset");
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn schema_mismatch_resets_channel() {
    let mut owner = owner();
    owner.open_channel(ChannelId::new(1));
    owner
        .handle(ChannelId::new(1), hello("/main", 0, 2, 0))
        .expect("peer violation is reset");
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn second_hello_resets_channel() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    owner
        .handle(ChannelId::new(1), hello("/main", 0, 1, 0))
        .expect("peer violation is reset");
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn wrong_direction_messages_reset_channel() {
    for message in [
        SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![],
        },
        SyncMessage::Delta {
            seq: 1,
            ops: vec![],
        },
    ] {
        let mut owner = owner();
        owner.open_channel(ChannelId::new(1));
        owner
            .handle(ChannelId::new(1), OwnerInput::Message(message))
            .expect("peer violation is reset");
        assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
    }
}

#[test]
fn resync_before_hello_resets_channel() {
    let mut owner = owner();
    owner.open_channel(ChannelId::new(1));
    owner
        .handle(ChannelId::new(1), OwnerInput::Message(SyncMessage::Resync))
        .expect("peer violation is reset");
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn resync_clears_queued_deltas_and_snapshots_current_tip() {
    let mut owner = owner();
    apply(&mut owner, "one");
    bind(&mut owner, 1, 1);
    assert_eq!(drain(&mut owner), vec![]);
    apply(&mut owner, "two");
    apply(&mut owner, "three");
    owner
        .handle(ChannelId::new(1), OwnerInput::Message(SyncMessage::Resync))
        .expect("resync accepted");
    let out = drain(&mut owner);
    assert_eq!(out.len(), 1, "queued deltas are discarded");
    assert!(matches!(
        &out[0].1,
        OwnerOutput::Message(SyncMessage::Snapshot {
            seq: 3,
            incarnation: 7,
            ..
        })
    ));
}

#[test]
fn resync_mid_catchup_drain_discards_remainder_and_orders_live_after_snapshot() {
    let mut owner = owner();
    apply(&mut owner, "one");
    apply(&mut owner, "two");
    apply(&mut owner, "three");
    bind(&mut owner, 1, 1);
    let first = owner.poll_outbound().expect("first catchup delta");
    assert!(matches!(
        first.1,
        OwnerOutput::Message(SyncMessage::Delta { seq: 2, .. })
    ));
    apply(&mut owner, "four");
    owner
        .handle(ChannelId::new(1), OwnerInput::Message(SyncMessage::Resync))
        .expect("resync accepted");
    let next = owner.poll_outbound().expect("snapshot after resync");
    assert_eq!(next.0, ChannelId::new(1));
    assert!(matches!(
        next.1,
        OwnerOutput::Message(SyncMessage::Snapshot {
            seq: 4,
            incarnation: 7,
            ..
        })
    ));
    assert_eq!(
        drain(&mut owner),
        vec![],
        "stale catchup and live are discarded"
    );
    apply(&mut owner, "five");
    let out = drain(&mut owner);
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0].1,
        OwnerOutput::Message(SyncMessage::Delta { seq: 5, .. })
    ));
}

#[test]
fn resync_propagates_snapshot_too_large() {
    let mut owner = owner();
    for index in 0..17 {
        let key = format!("k{index:03}");
        let grown = Batch::new(vec![DeltaOp::new(
            Path::root(),
            Op::map_set(&key, Node::string(&"x".repeat(64 * 1024))),
        )]);
        owner.apply("/main", &grown).expect("valid batch");
    }
    let tip = owner.tip("/main").expect("stream");
    bind(&mut owner, 1, tip);
    assert_eq!(drain(&mut owner), vec![], "resume at tip sends nothing");
    let error = owner
        .handle(ChannelId::new(1), OwnerInput::Message(SyncMessage::Resync))
        .expect_err("snapshot exceeds owner bound");
    assert_eq!(error.code(), "sync_owner.snapshot_too_large");
}

#[test]
fn live_fanout_is_ordered_for_replicas_and_streams_are_independent() {
    let mut owner = Owner::new();
    owner.register_stream(spec("/a", 7)).expect("valid");
    owner.register_stream(spec("/b", 8)).expect("valid");
    for (channel, stream, incarnation) in [(1, "/a", 7), (2, "/a", 7), (3, "/b", 8)] {
        owner.open_channel(ChannelId::new(channel));
        owner
            .handle(ChannelId::new(channel), hello(stream, incarnation, 1, 0))
            .expect("hello");
    }
    assert_eq!(drain(&mut owner).len(), 3);
    owner.apply("/a", &batch("a1")).expect("valid");
    let out = drain(&mut owner);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].0, ChannelId::new(1));
    assert_eq!(out[1].0, ChannelId::new(2));
    owner.apply("/b", &batch("b1")).expect("valid");
    let out = drain(&mut owner);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, ChannelId::new(3));
}

#[test]
fn live_queue_len_overflow_resets_channel() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    assert_eq!(drain(&mut owner).len(), 1);
    for index in 0..=REPLICA_QUEUE_LEN {
        apply(&mut owner, &index.to_string());
    }
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn live_queue_bytes_overflow_resets_channel() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    assert_eq!(drain(&mut owner).len(), 1);
    let encoded_len = encode_batch(&repeated_large_batch()).len();
    assert!(encoded_len < REPLICA_QUEUE_BYTES);
    assert!(encoded_len * 2 > REPLICA_QUEUE_BYTES);
    for _ in 0..2 {
        owner
            .apply("/main", &repeated_large_batch())
            .expect("valid large batch");
    }
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
}

#[test]
fn invalid_apply_journals_nothing_and_does_not_advance_tip() {
    let mut owner = owner();
    apply(&mut owner, "one");
    let before = owner.state("/main").expect("stream").clone();
    let invalid = Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::MapRemove {
            key: "absent".to_owned(),
        },
    )]);
    let error = owner.apply("/main", &invalid).expect_err("invalid batch");
    assert_eq!(error.code(), "sync_owner.invalid_batch");
    assert_eq!(owner.tip("/main"), Some(1));
    assert_eq!(owner.state("/main"), Some(&before));
    bind(&mut owner, 1, 1);
    assert_eq!(drain(&mut owner), vec![], "no phantom invalid delta");
}

#[test]
fn unknown_or_oversized_apply_journals_nothing_and_fans_nothing_out() {
    let mut owner = owner();
    assert_eq!(
        owner.apply("/missing", &batch("x")),
        Err(OwnerError::UnknownStream)
    );

    let oversized = Batch::new(
        (0..18)
            .map(|_| {
                DeltaOp::new(
                    Path::root(),
                    Op::map_set("value", Node::string(&"x".repeat(60_000))),
                )
            })
            .collect(),
    );
    let len = encode_batch(&oversized).len();
    assert!(len > MAX_SNAPSHOT_BYTES);
    bind(&mut owner, 1, 0);
    assert_eq!(drain(&mut owner).len(), 1);
    assert_eq!(
        owner.apply("/main", &oversized),
        Err(OwnerError::OpsTooLarge { len })
    );
    assert_eq!(owner.tip("/main"), Some(0));
    assert_eq!(drain(&mut owner), vec![]);
}

#[test]
fn snapshot_size_bounded_and_oversize_is_owner_error() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    let OwnerOutput::Message(SyncMessage::Snapshot { payload, .. }) = only_output(&mut owner)
    else {
        panic!("expected snapshot");
    };
    assert!(payload.len() <= MAX_SNAPSHOT_BYTES, "INV-SP-5");

    let mut large_map = std::collections::BTreeMap::new();
    for index in 0..17 {
        large_map.insert(format!("k{index:03}"), Node::string(&"x".repeat(64 * 1024)));
    }
    let mut oversized = Owner::new();
    oversized
        .register_stream(StreamSpec::memory(
            "/large",
            3,
            1,
            Node::Map(large_map),
            Registry::new(),
        ))
        .expect("state itself is within node bounds");
    oversized.open_channel(ChannelId::new(1));
    let error = oversized
        .handle(ChannelId::new(1), hello("/large", 0, 1, 0))
        .expect_err("snapshot exceeds owner bound");
    assert_eq!(error.code(), "sync_owner.snapshot_too_large");
}

#[test]
fn remove_stream_resets_bound_channels() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    assert_eq!(drain(&mut owner).len(), 1);
    assert!(owner.remove_stream("/main"));
    assert_eq!(only_output(&mut owner), OwnerOutput::Reset);
    assert_eq!(owner.state("/main"), None);
}

#[test]
fn closed_releases_channel_state() {
    let mut owner = owner();
    bind(&mut owner, 1, 0);
    assert_eq!(drain(&mut owner).len(), 1);
    owner
        .handle(ChannelId::new(1), OwnerInput::Closed)
        .expect("close is infallible");
    apply(&mut owner, "no fanout");
    assert_eq!(drain(&mut owner), vec![]);
}

#[test]
fn registration_rejects_invalid_duplicate_reused_zero_and_invalid_state() {
    let cases = [
        (spec("bad", 1), OwnerError::InvalidStreamName),
        (spec("/zero", 0), OwnerError::ZeroIncarnation),
    ];
    for (spec, expected) in cases {
        let mut owner = Owner::new();
        assert_eq!(owner.register_stream(spec), Err(expected));
    }

    let mut owner = owner();
    assert_eq!(
        owner.register_stream(spec("/main", 8)),
        Err(OwnerError::DuplicateStream)
    );
    assert!(owner.remove_stream("/main"));
    assert_eq!(
        owner.register_stream(spec("/main", 7)),
        Err(OwnerError::IncarnationReuse)
    );
    owner
        .register_stream(spec("/main", 9))
        .expect("fresh incarnation");

    let invalid = StreamSpec::memory(
        "/invalid",
        1,
        1,
        Node::Object(ObjectNode {
            type_name: "missing".to_owned(),
            fields: Default::default(),
        }),
        Registry::new(),
    );
    assert!(matches!(
        Owner::new().register_stream(invalid),
        Err(OwnerError::InvalidInitialState(_))
    ));
}

struct FailingJournal;

impl JournalStore for FailingJournal {
    fn append(&mut self, _: u64, _: &[u8]) -> Result<(), OwnerError> {
        Err(OwnerError::JournalSequence)
    }

    fn get(&self, _: u64) -> Option<&[u8]> {
        None
    }

    fn oldest(&self) -> Option<u64> {
        None
    }

    fn len(&self) -> usize {
        0
    }

    fn is_empty(&self) -> bool {
        true
    }

    fn bytes(&self) -> usize {
        0
    }
}

#[test]
fn journal_failure_leaves_state_and_tip_unchanged() {
    let mut spec = spec("/failing", 4);
    spec.journal = Box::new(FailingJournal);
    let mut owner = Owner::new();
    owner.register_stream(spec).expect("valid registration");
    assert_eq!(
        owner.apply("/failing", &batch("x")),
        Err(OwnerError::JournalSequence)
    );
    assert_eq!(owner.tip("/failing"), Some(0));
    assert_eq!(
        owner.state("/failing"),
        Some(&Node::Map(Default::default()))
    );
}

#[test]
fn memory_journal_rejects_non_contiguous_append() {
    let mut journal = MemoryJournal::new();
    assert_eq!(
        journal.try_append(2, b"x"),
        Err(OwnerError::JournalSequence)
    );
    journal.try_append(1, b"x").expect("first seq");
    assert_eq!(journal.get(1), Some(&b"x"[..]));
}
