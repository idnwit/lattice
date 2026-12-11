# 04 — Sync resume

Status: draft
Owns: journal retention, snapshot consistency, replica phases, the resync state machine, boundedness.

Abstract: this child of [04-sync-protocol.md](04-sync-protocol.md) owns how a replica catches up and recovers: the owner's journal, snapshot semantics, the replica phase machine, and every boundedness limit. Durability is owned by stream and product contracts, not here; the sync substrate supports both memory-only and durable stream incarnations.

## Channel lifecycle

- SP-57: Exactly one `hello` is valid per channel; a second `hello` resets the channel.
- SP-58: The owner sends no message before receiving `hello`.
- SP-59: A wrong-direction message, such as the owner receiving `snapshot` or `delta` or the replica receiving `hello`, resets the channel.
- SP-34: The owner receiving `hello` for a stream it does not serve closes (resets) the channel.
- SP-60: A reconnect or a new stream subscription is always a new channel with a fresh `hello`; channels are never reused.

## Snapshot and journal consistency

- SP-61: A snapshot's `seq` equals the owner's tip at emission.
- SP-62: An empty stream (no deltas yet) has tip 0, so its snapshot carries `seq` 0.
- SP-12: The owner keeps a bounded journal of recent deltas covering a contiguous range `oldest..=tip`.
- SP-63: The journal is bounded in count and bytes; eviction is oldest-first and keeps the range contiguous.
- SP-64: Journal, tip, and snapshots share one stream incarnation; an owner restarting without proven continuity allocates a fresh incarnation, starts a clean journal, and serves every replica by snapshot.
- SP-73: An incarnation is never reused for the same stream after continuity is broken; a fresh random u64 or durable monotone epoch satisfies this rule.
- SP-10: The owner sends a snapshot, never history, for any `hello` it cannot serve whole from the journal — `last_seq = 0`, incarnation mismatch, journal trimmed past `last_seq`, or `last_seq` beyond the owner's current tip.
- SP-35: A snapshot is always acceptable to the replica regardless of its current watermark and resets the watermark to the snapshot's `seq`, including downward.
- SP-36: The owner treats `resync` exactly as `hello` for the current incarnation with `last_seq` 0 on the same channel.
- SP-11: After a snapshot, live deltas continue from watermark + 1.
- SP-15: Correctness never depends on journal retention; the snapshot is the universal fallback.
- SP-17: When the owner emits a snapshot at watermark W it discards queued or unsent deltas with `seq ≤ W` for that replica.
- SP-18: The replica ignores any `delta` with `seq` at or below its currently applied watermark.

## Owner hello response

| `last_seq` condition | Owner response |
|---|---|
| `0` or incarnation mismatch | snapshot at tip, then live deltas |
| journal covers `last_seq + 1` … `tip` | missing deltas only, then live |
| equal to tip | nothing; live deltas continue |
| trimmed (below `oldest − 1` gaps) or beyond tip | snapshot at tip, then live deltas |

- SP-13: A reconnecting replica whose `last_seq` the journal covers receives only the missing deltas, no snapshot.
- SP-14: A `hello` with `last_seq` equal to the tip means the replica is caught up: the owner sends nothing and live deltas continue.

## Replica phases

```mermaid
stateDiagram-v2
    [*] --> AwaitingSnapshot: hello sent
    AwaitingSnapshot --> Live: first snapshot or contiguous delta applied
    Live --> ResyncPending: seq gap, watermark mismatch, or corruption
    ResyncPending --> Live: fresh snapshot applied
    ResyncPending --> [*]: attempts exhausted — close channel, report failure
```

| Phase | Replica behavior |
|---|---|
| AwaitingSnapshot | applies a snapshot or contiguous deltas; any other delta pattern is corruption → desync |
| Live | watermark advances contiguously; presenting current state |
| ResyncPending | resync sent; ignores all deltas until the fresh snapshot; retains last confirmed state for presentation |

- SP-16: Any seq gap or watermark mismatch makes the replica declare desync and send `resync`, retaining its last confirmed state for presentation until the fresh snapshot arrives and discarding it only then; no repair beyond re-snapshot exists.
- SP-65: In ResyncPending the replica ignores every `delta` until the fresh snapshot arrives.
- SP-66: Duplicate desync triggers while one `resync` is outstanding are idempotent; the replica does not resend.
- SP-67: Consecutive resync attempts on one channel are bounded; exhausting them closes the channel and fails the stream for the replica.

## Boundedness

- SP-28: Every node type's state must be bounded, and the owning stream type trims inside its own deltas.
- SP-29: The owner must emit trimming ops so the snapshot payload always fits `MAX_SNAPSHOT_BYTES`; violating this is an owner bug, not a replica fault.
- SP-30: `MAX_SNAPSHOT_BYTES` is at most `MAX_FRAME_LEN` of [03-rpc.md](03-rpc.md); no chunking exists in v1.
- SP-37: Every frame, including delta payloads, must fit `MAX_FRAME_LEN` of [03-rpc.md](03-rpc.md); an owner emitting a larger op is an owner bug, not a replica fault.
- SP-68: Per-replica catchup and live outbound queues are bounded; overflow resets that replica's channel.
- SP-31: Specific bounds belong to app-level specs, not here.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `JOURNAL_LEN` | max deltas retained per stream for resume | code const |
| `JOURNAL_BYTES` | max total bytes of the per-stream journal | code const |
| `MAX_BATCH_OPS` | max ops in one delta batch | code const |
| `MAX_SNAPSHOT_BYTES` | largest accepted snapshot payload | code const |
| `RESYNC_MAX_ATTEMPTS` | max consecutive resyncs per channel before failure | code const |
| `REPLICA_QUEUE_LEN` | max queued outbound messages per replica, catchup and live each | code const |

## Invariants

- INV-SP-4: A replica resumed from journal-only deltas reaches the same state as one resumed from snapshot — proptest `journal_resume_equivalence`.
- INV-SP-5: Snapshot size stays within `MAX_SNAPSHOT_BYTES` under bounded trimming — test `snapshot_size_bounded`.
- INV-SP-6: A desynced replica reconverges to exact owner state after resync — sans-IO test `resync_converges`.
- INV-SP-7: The journal stays contiguous and within count and byte bounds under any eviction sequence — proptest `journal_eviction_invariants`.
