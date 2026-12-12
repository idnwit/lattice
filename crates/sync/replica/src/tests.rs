use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Registry, encode_batch, encode_node};
use lattice_sync_wire::{SyncMessage, encode_message};

use crate::{
    MAX_SNAPSHOT_BYTES, Phase, RESYNC_MAX_ATTEMPTS, Replica, ReplicaConfig, ReplicaError,
    ReplicaInput, ReplicaOutput, ResumePoint,
};

fn config() -> ReplicaConfig {
    ReplicaConfig {
        stream: "/main".to_owned(),
        schema_version: 1,
        registry: Registry::new(),
    }
}

fn replica() -> Replica {
    Replica::new(ReplicaConfig {
        registry: Registry::new(),
        ..config()
    })
    .expect("valid config")
}

fn batch(key: &str, text: &str) -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set(key, Node::string(text)),
    )])
}

fn frame(message: &SyncMessage) -> ReplicaInput {
    ReplicaInput::Frame(encode_message(message))
}

fn snapshot(seq: u64, incarnation: u64, node: &Node) -> ReplicaInput {
    frame(&SyncMessage::Snapshot {
        seq,
        incarnation,
        payload: encode_node(node),
    })
}

fn delta(seq: u64, batch: &Batch) -> ReplicaInput {
    frame(&SyncMessage::Delta {
        seq,
        ops: encode_batch(batch),
    })
}

fn state_node(key: &str, text: &str) -> Node {
    let mut map = std::collections::BTreeMap::new();
    map.insert(key.to_owned(), Node::string(text));
    Node::Map(map)
}

fn drain(replica: &mut Replica) -> Vec<ReplicaOutput> {
    let mut out = Vec::new();
    while let Some(output) = replica.poll_output() {
        out.push(output);
    }
    out
}

fn open(replica: &mut Replica) -> Vec<ReplicaOutput> {
    replica.handle(ReplicaInput::ChannelOpened);
    drain(replica)
}

fn open_live(replica: &mut Replica) {
    open(replica);
    replica.handle(snapshot(0, 7, &Node::Map(Default::default())));
    assert_eq!(replica.phase(), Phase::Live);
    assert!(drain(replica).is_empty());
}

#[test]
fn initial_hello_uses_zero_incarnation_and_last_seq() {
    let mut replica = replica();
    assert_eq!(replica.phase(), Phase::Idle);
    let outputs = open(&mut replica);
    assert_eq!(
        outputs,
        vec![ReplicaOutput::Send(SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 0,
            schema_version: 1,
            last_seq: 0,
        })]
    );
    assert_eq!(replica.phase(), Phase::AwaitingSnapshot);
}

#[test]
fn valid_snapshot_transitions_live_and_adopts_incarnation() {
    let mut replica = replica();
    open(&mut replica);
    replica.handle(snapshot(4, 9, &state_node("k", "v")));
    assert_eq!(replica.phase(), Phase::Live);
    assert_eq!(replica.incarnation(), 9);
    assert_eq!(replica.watermark(), 4);
    assert_eq!(replica.state(), Some(&state_node("k", "v")));
    assert_eq!(
        replica.resume_point(),
        ResumePoint {
            incarnation: 9,
            watermark: 4
        }
    );
}

#[test]
fn contiguous_delta_applies_and_stale_is_ignored() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(1, &batch("a", "one")));
    assert_eq!(replica.watermark(), 1);
    assert_eq!(replica.state(), Some(&state_node("a", "one")));
    for seq in [0, 1] {
        replica.handle(delta(seq, &batch("b", "stale")));
    }
    assert_eq!(replica.watermark(), 1);
    assert_eq!(replica.state(), Some(&state_node("a", "one")));
    assert_eq!(replica.phase(), Phase::Live);
    assert!(drain(&mut replica).is_empty());
}

#[test]
fn gap_triggers_exactly_one_resync_and_duplicates_do_not_resend() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(1, &batch("a", "one")));
    replica.handle(delta(3, &batch("b", "gap")));
    assert_eq!(replica.phase(), Phase::ResyncPending);
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
    replica.handle(delta(5, &batch("c", "more")));
    replica.handle(delta(2, &batch("d", "late")));
    assert!(drain(&mut replica).is_empty(), "no resend in ResyncPending");
    assert_eq!(
        replica.watermark(),
        1,
        "watermark retained for presentation"
    );
}

#[test]
fn corrupt_batch_is_atomic_and_retains_confirmed_state() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(1, &batch("a", "one")));
    let corrupt = Batch::new(vec![
        DeltaOp::new(Path::root(), Op::map_set("b", Node::string("two"))),
        DeltaOp::new(
            Path::root(),
            Op::MapRemove {
                key: "absent".to_owned(),
            },
        ),
    ]);
    replica.handle(delta(2, &corrupt));
    assert_eq!(replica.phase(), Phase::ResyncPending);
    assert_eq!(replica.watermark(), 1);
    assert_eq!(
        replica.state(),
        Some(&state_node("a", "one")),
        "no partial apply of the corrupt batch"
    );
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
}

#[test]
fn undecodable_batch_desyncs() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(frame(&SyncMessage::Delta {
        seq: 1,
        ops: vec![0xff, 0xff, 0xff],
    }));
    assert_eq!(replica.phase(), Phase::ResyncPending);
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
}

#[test]
fn first_delta_without_confirmed_state_desyncs() {
    let mut replica = replica();
    open(&mut replica);
    replica.handle(delta(1, &batch("a", "one")));
    assert_eq!(replica.phase(), Phase::ResyncPending, "SP-111");
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
    assert_eq!(replica.state(), None);
}

#[test]
fn malformed_noncanonical_and_wrong_direction_frames_reset() {
    let mut garbage = vec![0xff; 7];
    let mut trailing = encode_message(&SyncMessage::Delta {
        seq: 1,
        ops: vec![0],
    });
    trailing.push(0);
    let wrong_direction = [
        encode_message(&SyncMessage::Resync),
        encode_message(&SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 0,
            schema_version: 1,
            last_seq: 0,
        }),
    ];
    garbage.append(&mut trailing.clone());
    for (case, bytes) in [
        ("garbage", garbage),
        ("trailing", trailing),
        ("wrong_direction_resync", wrong_direction[0].clone()),
        ("wrong_direction_hello", wrong_direction[1].clone()),
    ] {
        let mut replica = replica();
        open_live(&mut replica);
        replica.handle(ReplicaInput::Frame(bytes));
        assert_eq!(
            drain(&mut replica),
            vec![ReplicaOutput::Reset],
            "case={case}"
        );
        assert_eq!(replica.phase(), Phase::Idle, "case={case}");
        assert!(replica.state().is_some(), "case={case} retains state");
    }
}

#[test]
fn frames_without_open_channel_are_ignored() {
    let mut replica = replica();
    replica.handle(delta(1, &batch("a", "one")));
    replica.handle(ReplicaInput::Frame(vec![0xff]));
    assert_eq!(replica.phase(), Phase::Idle);
    assert!(drain(&mut replica).is_empty());
}

#[test]
fn oversized_or_invalid_snapshot_desyncs() {
    let oversized = frame(&SyncMessage::Snapshot {
        seq: 0,
        incarnation: 7,
        payload: vec![0; MAX_SNAPSHOT_BYTES + 1],
    });
    let invalid = frame(&SyncMessage::Snapshot {
        seq: 0,
        incarnation: 7,
        payload: vec![0xff; 4],
    });
    let zero_incarnation = frame(&SyncMessage::Snapshot {
        seq: 0,
        incarnation: 0,
        payload: encode_node(&Node::Map(Default::default())),
    });
    for (case, input) in [
        ("oversized", oversized),
        ("invalid", invalid),
        ("zero_incarnation", zero_incarnation),
    ] {
        let mut replica = replica();
        open(&mut replica);
        replica.handle(input);
        assert_eq!(replica.phase(), Phase::ResyncPending, "case={case}");
        assert_eq!(
            drain(&mut replica),
            vec![ReplicaOutput::Send(SyncMessage::Resync)],
            "case={case}"
        );
    }
}

#[test]
fn snapshot_in_live_resets_watermark_in_both_directions() {
    let mut replica = replica();
    open_live(&mut replica);
    for seq in 1..=3 {
        replica.handle(delta(seq, &batch("a", "live")));
    }
    assert_eq!(replica.watermark(), 3);
    replica.handle(snapshot(1, 8, &state_node("x", "down")));
    assert_eq!(replica.watermark(), 1, "downward reset per SP-35");
    assert_eq!(replica.incarnation(), 8, "incarnation replaced per SP-99");
    assert_eq!(replica.state(), Some(&state_node("x", "down")));
    replica.handle(snapshot(9, 8, &state_node("y", "up")));
    assert_eq!(replica.watermark(), 9);
    replica.handle(delta(10, &batch("z", "next")));
    assert_eq!(replica.watermark(), 10);
    assert!(drain(&mut replica).is_empty());
}

#[test]
fn successful_snapshot_resets_consecutive_resync_counter() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(2, &batch("a", "gap")));
    assert_eq!(replica.phase(), Phase::ResyncPending);
    drain(&mut replica);
    replica.handle(snapshot(1, 7, &state_node("a", "fixed")));
    assert_eq!(replica.phase(), Phase::Live);
    let mut resyncs = 0;
    for round in 0..4 {
        let input = if round == 0 {
            delta(3, &batch("b", "gap"))
        } else {
            frame(&SyncMessage::Snapshot {
                seq: 0,
                incarnation: 7,
                payload: vec![0xff; 4],
            })
        };
        replica.handle(input);
        let outputs = drain(&mut replica);
        if round < 3 {
            assert_eq!(
                outputs,
                vec![ReplicaOutput::Send(SyncMessage::Resync)],
                "round={round} counter was reset, so three fresh attempts exist"
            );
            resyncs += 1;
        } else {
            assert_eq!(outputs, vec![ReplicaOutput::Failed], "round={round}");
        }
    }
    assert_eq!(resyncs, 3, "RESYNC_MAX_ATTEMPTS counts per channel");
}

#[test]
fn corrupt_snapshots_exhaust_budget_then_fail() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(2, &batch("a", "gap")));
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
    assert_eq!(RESYNC_MAX_ATTEMPTS, 3, "spec constant");
    for attempt in 2..=RESYNC_MAX_ATTEMPTS {
        replica.handle(frame(&SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![0xff; 4],
        }));
        assert_eq!(
            drain(&mut replica),
            vec![ReplicaOutput::Send(SyncMessage::Resync)],
            "attempt={attempt} corrupt snapshot permits one further resync"
        );
        assert_eq!(replica.phase(), Phase::ResyncPending);
    }
    replica.handle(frame(&SyncMessage::Snapshot {
        seq: 0,
        incarnation: 7,
        payload: vec![0xff; 4],
    }));
    assert_eq!(drain(&mut replica), vec![ReplicaOutput::Failed]);
    assert_eq!(replica.phase(), Phase::Idle);
    assert!(
        replica.state().is_some(),
        "confirmed state survives failure for presentation"
    );
}

#[test]
fn resync_pending_ignores_all_deltas() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(1, &batch("a", "one")));
    replica.handle(delta(3, &batch("b", "gap")));
    drain(&mut replica);
    for seq in [2, 3, 4] {
        replica.handle(delta(seq, &batch("c", "ignored")));
    }
    assert_eq!(replica.watermark(), 1, "SP-65 ignores every delta");
    assert_eq!(replica.state(), Some(&state_node("a", "one")));
    assert!(drain(&mut replica).is_empty());
}

#[test]
fn channel_close_and_reopen_echoes_retained_resume_point() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(1, &batch("a", "one")));
    replica.handle(ReplicaInput::ChannelClosed);
    assert_eq!(replica.phase(), Phase::Idle);
    assert_eq!(replica.state(), Some(&state_node("a", "one")));
    assert_eq!(replica.watermark(), 1);
    assert!(drain(&mut replica).is_empty());
    let outputs = open(&mut replica);
    assert_eq!(
        outputs,
        vec![ReplicaOutput::Send(SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 7,
            schema_version: 1,
            last_seq: 1,
        })],
        "SP-72 echoes retained incarnation and watermark"
    );
    assert_eq!(replica.phase(), Phase::AwaitingSnapshot);
}

#[test]
fn close_clears_pending_outputs_of_the_dead_channel() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(2, &batch("a", "gap")));
    replica.handle(ReplicaInput::ChannelClosed);
    assert!(
        drain(&mut replica).is_empty(),
        "resync belongs to the dead channel"
    );
}

#[test]
fn with_confirmed_resumes_from_journal_without_snapshot() {
    let mut replica = Replica::with_confirmed(config(), state_node("a", "kept"), 7, 5)
        .expect("valid confirmed state");
    assert_eq!(replica.phase(), Phase::Idle);
    let outputs = open(&mut replica);
    assert_eq!(
        outputs,
        vec![ReplicaOutput::Send(SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 7,
            schema_version: 1,
            last_seq: 5,
        })]
    );
    replica.handle(delta(6, &batch("b", "caught-up")));
    assert_eq!(
        replica.phase(),
        Phase::Live,
        "contiguous delta in AwaitingSnapshot"
    );
    assert_eq!(replica.watermark(), 6);
    let mut want = std::collections::BTreeMap::new();
    want.insert("a".to_owned(), Node::string("kept"));
    want.insert("b".to_owned(), Node::string("caught-up"));
    assert_eq!(replica.state(), Some(&Node::Map(want)));
    assert!(drain(&mut replica).is_empty());
}

#[test]
fn with_confirmed_gap_in_awaiting_snapshot_desyncs() {
    let mut replica = Replica::with_confirmed(config(), state_node("a", "kept"), 7, 5)
        .expect("valid confirmed state");
    open(&mut replica);
    replica.handle(delta(8, &batch("b", "gap")));
    assert_eq!(replica.phase(), Phase::ResyncPending);
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
}

#[test]
fn constructor_validation_rejects_bad_input() {
    let bad_name = Replica::new(ReplicaConfig {
        stream: "main".to_owned(),
        ..config()
    });
    assert_eq!(
        bad_name.err().map(|error| error.code()),
        Some("sync_replica.invalid_stream_name")
    );
    let zero = Replica::with_confirmed(config(), Node::Map(Default::default()), 0, 0);
    assert!(matches!(zero, Err(ReplicaError::ZeroIncarnation)));
    let invalid_state = Replica::with_confirmed(config(), Node::string(&"x".repeat(100_000)), 7, 0);
    assert!(matches!(
        invalid_state,
        Err(ReplicaError::InvalidConfirmedState(_))
    ));
}

#[test]
fn duplicate_channel_opened_is_a_noop() {
    let mut replica = replica();
    let first = open(&mut replica);
    assert_eq!(first.len(), 1, "exactly one hello");
    replica.handle(ReplicaInput::ChannelOpened);
    assert!(
        drain(&mut replica).is_empty(),
        "no second hello while a channel is open"
    );
    assert_eq!(replica.phase(), Phase::AwaitingSnapshot);
    // After a close the next open is a fresh channel and does hello again.
    replica.handle(ReplicaInput::ChannelClosed);
    replica.handle(ReplicaInput::ChannelOpened);
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 0,
            schema_version: 1,
            last_seq: 0,
        })],
        "a fresh channel requires ChannelClosed first"
    );
}

#[test]
fn reset_survives_channel_close_before_drain() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(ReplicaInput::Frame(vec![0xff; 7]));
    replica.handle(ReplicaInput::ChannelClosed);
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Reset],
        "terminal Reset stays observable when the close lands first"
    );
    assert_eq!(replica.phase(), Phase::Idle);
    assert!(replica.state().is_some(), "confirmed state retained");
}

#[test]
fn failed_survives_channel_close_before_drain() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(2, &batch("a", "gap")));
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Send(SyncMessage::Resync)]
    );
    for _ in 2..=RESYNC_MAX_ATTEMPTS {
        replica.handle(frame(&SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![0xff; 4],
        }));
        assert_eq!(
            drain(&mut replica),
            vec![ReplicaOutput::Send(SyncMessage::Resync)]
        );
    }
    replica.handle(frame(&SyncMessage::Snapshot {
        seq: 0,
        incarnation: 7,
        payload: vec![0xff; 4],
    }));
    replica.handle(ReplicaInput::ChannelClosed);
    assert_eq!(
        drain(&mut replica),
        vec![ReplicaOutput::Failed],
        "terminal Failed stays observable when the close lands first"
    );
}

#[test]
fn close_still_drops_dead_channel_sends() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(2, &batch("a", "gap")));
    replica.handle(ReplicaInput::ChannelClosed);
    assert!(
        drain(&mut replica).is_empty(),
        "resync send belongs to the dead channel"
    );
}

fn exhaust_resync_budget(replica: &mut Replica) {
    for _ in 2..=RESYNC_MAX_ATTEMPTS {
        replica.handle(frame(&SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![0xff; 4],
        }));
        drain(replica);
    }
    replica.handle(frame(&SyncMessage::Snapshot {
        seq: 0,
        incarnation: 7,
        payload: vec![0xff; 4],
    }));
}

fn fail_replica(replica: &mut Replica) {
    open_live(replica);
    replica.handle(delta(2, &batch("a", "gap")));
    drain(replica);
    exhaust_resync_budget(replica);
    assert_eq!(drain(replica), vec![ReplicaOutput::Failed]);
    assert!(replica.is_failed(), "resync exhaustion is terminal");
}

#[test]
fn reopening_failed_subscription_is_a_noop() {
    let mut replica = replica();
    fail_replica(&mut replica);
    assert_eq!(replica.phase(), Phase::Idle);
    let state_before = replica.state().cloned();
    let resume_before = replica.resume_point();
    replica.handle(ReplicaInput::ChannelOpened);
    assert!(
        drain(&mut replica).is_empty(),
        "SP-115: a failed subscription never reopens"
    );
    assert_eq!(replica.phase(), Phase::Idle);
    assert!(
        replica.is_failed(),
        "the failure latch is permanent for this engine"
    );
    replica.handle(ReplicaInput::ChannelClosed);
    replica.handle(ReplicaInput::ChannelOpened);
    assert!(drain(&mut replica).is_empty(), "even after a close input");
    assert_eq!(
        replica.state().cloned(),
        state_before,
        "confirmed state stays readable for presentation"
    );
    assert_eq!(
        replica.resume_point(),
        resume_before,
        "resume point stays readable"
    );
}

#[test]
fn fresh_subscription_retries_with_retained_state() {
    let mut replica = replica();
    open_live(&mut replica);
    replica.handle(delta(1, &batch("a", "kept")));
    drain(&mut replica);
    replica.handle(delta(3, &batch("b", "gap")));
    drain(&mut replica);
    exhaust_resync_budget(&mut replica);
    drain(&mut replica);
    assert!(replica.is_failed());
    let retained_state = replica.state().cloned().expect("confirmed state");
    let resume = replica.resume_point();
    assert_eq!(
        resume,
        ResumePoint {
            incarnation: 7,
            watermark: 1
        }
    );

    let mut fresh = Replica::with_confirmed(config(), retained_state.clone(), 7, 1)
        .expect("retained state seeds a fresh subscription");
    assert!(!fresh.is_failed());
    let outputs = open(&mut fresh);
    assert_eq!(
        outputs,
        vec![ReplicaOutput::Send(SyncMessage::Hello {
            stream: "/main".to_owned(),
            incarnation: 7,
            schema_version: 1,
            last_seq: 1,
        })],
        "the retry hello echoes the retained resume point"
    );
    fresh.handle(delta(2, &batch("b", "caught-up")));
    assert_eq!(fresh.phase(), Phase::Live);
    assert_eq!(fresh.watermark(), 2);
}

#[test]
fn is_failed_stays_false_through_closes_and_resets() {
    let mut replica = replica();
    assert!(!replica.is_failed());
    open_live(&mut replica);
    replica.handle(ReplicaInput::ChannelClosed);
    assert!(!replica.is_failed(), "close is not failure");
    replica.handle(ReplicaInput::ChannelOpened);
    drain(&mut replica);
    replica.handle(ReplicaInput::Frame(vec![0xff; 7]));
    drain(&mut replica);
    assert!(!replica.is_failed(), "reset is not failure");
    replica.handle(ReplicaInput::ChannelOpened);
    assert_eq!(
        drain(&mut replica).len(),
        1,
        "a reset subscription still reopens"
    );
}

#[test]
fn same_inputs_produce_same_outputs() {
    fn scenario() -> (Vec<ReplicaOutput>, Phase, u64, u64) {
        let mut replica = replica();
        let mut outputs = Vec::new();
        let mut drive = |replica: &mut Replica, input: ReplicaInput| {
            replica.handle(input);
            outputs.extend(drain(replica));
        };
        drive(&mut replica, ReplicaInput::ChannelOpened);
        drive(&mut replica, snapshot(0, 7, &Node::Map(Default::default())));
        drive(&mut replica, delta(1, &batch("a", "one")));
        drive(&mut replica, delta(3, &batch("b", "gap")));
        drive(&mut replica, delta(4, &batch("c", "ignored")));
        drive(&mut replica, snapshot(3, 7, &state_node("d", "fresh")));
        drive(&mut replica, ReplicaInput::ChannelClosed);
        drive(&mut replica, ReplicaInput::ChannelOpened);
        (
            outputs,
            replica.phase(),
            replica.watermark(),
            replica.incarnation(),
        )
    }
    assert_eq!(scenario(), scenario(), "deterministic engine");
}
