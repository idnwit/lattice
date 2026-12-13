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
- SP-110: A `resync` before any `hello` resets the channel because no stream context exists.

## Snapshot and journal consistency

- SP-61: A snapshot's `seq` equals the owner's tip at emission.
- SP-62: An empty stream (no deltas yet) has tip 0, so its snapshot carries `seq` 0.
- SP-12: The owner keeps a bounded journal of recent deltas covering a contiguous range `oldest..=tip`.
- SP-63: The journal is bounded in count and bytes; eviction is oldest-first and keeps the range contiguous.
- SP-102: `JOURNAL_BYTES` counts only the sum of canonical encoded ops payload lengths.
- SP-103: Oldest-first eviction may empty the journal when one delta alone exceeds `JOURNAL_BYTES`.
- SP-109: An empty evicted journal falls back to snapshot under SP-15.
- SP-64: Journal, tip, and snapshots share one stream incarnation; an owner restarting without proven continuity allocates a fresh incarnation, starts a clean journal, and serves every replica by snapshot.
- SP-73: An incarnation is never reused for the same stream after continuity is broken; a fresh random nonzero u64 or durable nonzero epoch satisfies this rule.
- SP-100: A live stream incarnation is never 0, reserving 0 for "no confirmed incarnation" in a replica `hello` (SP-98).
- SP-114: A snapshot carrying incarnation 0 is corruption → desync.
- SP-104: The owner rejects registration of incarnation 0 or of an incarnation already retired for the same stream name.
- SP-10: The owner sends a snapshot, never history, for any `hello` it cannot serve whole from the journal — `last_seq = 0`, incarnation mismatch, journal trimmed past `last_seq`, or `last_seq` beyond the owner's current tip.
- SP-35: A snapshot is always acceptable to the replica regardless of its current watermark and resets the watermark to the snapshot's `seq`, including downward.
- SP-99: A snapshot is acceptable regardless of the replica's retained incarnation and replaces it with the carried one, because the owner is authoritative and channels are never reused.
- SP-36: The owner treats `resync` exactly as `hello` for the current incarnation with `last_seq` 0 on the same channel.
- SP-11: After a snapshot, live deltas continue from watermark + 1.
- SP-15: Correctness never depends on journal retention; the snapshot is the universal fallback.
- SP-17: When the owner emits a snapshot at watermark W it discards queued or unsent deltas with `seq ≤ W` for that replica.
- SP-18: The replica ignores any `delta` with `seq` at or below its currently applied watermark.
- SP-88: Until durable journal storage lands, owner journals and snapshots are memory-only behind the storage boundary, so every owner restart breaks continuity and allocates a fresh incarnation per SP-64.
- SP-123: Durable state a stream exposes, such as worker project records, lives in a store its stream contract owns, and a restarted owner serves it by snapshot under the fresh incarnation.

## Owner hello response

| `last_seq` condition | Owner response |
|---|---|
| `0` or incarnation mismatch | snapshot at tip, then live deltas |
| journal covers `last_seq + 1` … `tip` | missing deltas only, then live |
| equal to tip | nothing; live deltas continue |
| below `oldest − 1` (trimmed) or beyond tip | snapshot at tip, then live deltas |

- SP-105: A `hello` carrying incarnation 0 with `last_seq > 0` is an incarnation mismatch.
- SP-13: A reconnecting replica whose `last_seq` the journal covers receives only the missing deltas, no snapshot.
- SP-14: A `hello` with `last_seq` equal to the tip means the replica is caught up: the owner sends nothing and live deltas continue.

## Replica phases

```mermaid
stateDiagram-v2
    [*] --> AwaitingSnapshot: hello sent
    AwaitingSnapshot --> Live: first snapshot or contiguous delta applied
    AwaitingSnapshot --> ResyncPending: corruption or impossible delta pattern
    Live --> ResyncPending: seq gap, watermark mismatch, or corruption
    ResyncPending --> Live: fresh snapshot applied
    ResyncPending --> [*]: attempts exhausted — close channel, report failure
```

| Phase | Replica behavior |
|---|---|
| AwaitingSnapshot | applies a snapshot or contiguous deltas; any other delta pattern is corruption → desync |
| Live | watermark advances contiguously; snapshots remain acceptable under SP-35; presenting current state |
| ResyncPending | resync sent; ignores all deltas until the fresh snapshot; retains last confirmed state for presentation |

- SP-16: Any seq gap or watermark mismatch makes the replica declare desync and send `resync`, retaining its last confirmed state for presentation until the fresh snapshot arrives and discarding it only then; no repair beyond re-snapshot exists.
- SP-65: In ResyncPending the replica ignores every `delta` until the fresh snapshot arrives.
- SP-66: Duplicate desync triggers while one `resync` is outstanding are idempotent; the replica does not resend.
- SP-67: Consecutive resync attempts on one channel are bounded; exhausting them closes the channel and fails the stream for the replica.
- SP-111: A `delta` arriving while no confirmed state exists is corruption → desync, because `last_seq = 0` must be answered by a snapshot.
- SP-112: A resync attempt completes when any snapshot arrives; successful apply resets the consecutive counter, while a corrupt snapshot permits one further `resync` subject to SP-67.
- SP-113: v1 defines no resync timeout; a silent owner leaves the replica in ResyncPending until the channel closes or resets.
- SP-115: Resync exhaustion terminally fails that replica subscription; recovery is creating a fresh subscription, never reopening the failed one.

## Boundedness

- SP-28: Every node type's state must be bounded, and the owning stream type trims inside its own deltas.
- SP-29: The owner must emit trimming ops so the snapshot payload always fits `MAX_SNAPSHOT_BYTES`; violating this is an owner bug, not a replica fault.
- SP-30: `MAX_SNAPSHOT_BYTES` is at most `MAX_FRAME_LEN` of [03-rpc.md](03-rpc.md); no chunking exists in v1, and a larger received snapshot is corruption → desync.
- SP-37: Every frame, including delta payloads, must fit `MAX_FRAME_LEN` of [03-rpc.md](03-rpc.md); an owner emitting a larger op is an owner bug, not a replica fault.
- SP-108: The owner rejects a canonical encoded op batch larger than `MAX_SNAPSHOT_BYTES` before apply.
- SP-68: Catchup queues are structurally bounded by journal size.
- SP-106: Live queues are bounded by count and bytes.
- SP-107: Live queue overflow resets that replica's channel.
- SP-31: Specific bounds belong to app-level specs, not here.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `JOURNAL_LEN` | max deltas retained per stream for resume | code const |
| `JOURNAL_BYTES` | max total canonical ops payload bytes of the per-stream journal | code const |
| `MAX_BATCH_OPS` | max ops in one delta batch | code const |
| `MAX_SNAPSHOT_BYTES` | largest accepted snapshot payload | 1,048,512 bytes |
| `RESYNC_MAX_ATTEMPTS` | max consecutive resyncs per channel before failure (replica-local tuning, not wire-required) | code const |
| `REPLICA_QUEUE_LEN` | max live queued messages per replica | code const |
| `REPLICA_QUEUE_BYTES` | max live queued canonical ops payload bytes per replica | code const |

`MAX_SNAPSHOT_BYTES` is 1 MiB minus 64 bytes; 64 bytes is conservative postcard `SyncMessage` envelope headroom inside `MAX_FRAME_LEN`. The same headroom makes it the conservative encoded batch payload limit of SP-108.

## Invariants

- INV-SP-4: A replica resumed from journal-only deltas reaches the same state as one resumed from snapshot — proptest `journal_resume_equivalence`.
- INV-SP-5: Snapshot size stays within `MAX_SNAPSHOT_BYTES` under bounded trimming — test `snapshot_size_bounded`.
- INV-SP-6: A desynced replica reconverges to exact owner state after resync — sans-IO test `resync_converges`.
- INV-SP-7: The journal stays contiguous and within count and byte bounds under any eviction sequence — proptest `journal_eviction_invariants`.

## Open questions

- TBD: which component owns durable journal and snapshot storage once durability lands?
