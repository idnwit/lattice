# 04 — Sync protocol

Status: draft
Owns: owner-to-replica state replication: messages, resume, typed deltas, ordering, boundedness.

Abstract: sync replicates state from one owner (the worker, for everything inside it) to replicas (decks). The owner→replica-only scope concerns state; `hello`/`resync` are channel control messages, not state writes. Upstream intent and actions are ordinary rpc calls owned by apps, not this spec.

The protocol frames four message types on one binary channel of [03-rpc.md](03-rpc.md); one channel carries exactly one sync stream, no multiplexing. State is a tree of typed nodes, and deltas are typed operations addressed by path.

One mechanism serves all use cases; there is no Log/State/Series/Doc stream-kind distinction at this layer.

```mermaid
flowchart TB
    sync["sync: hello / snapshot / delta / resync — this spec"] -->|framed on| rpc["rpc: binary channel, framing, postcard — 03-rpc.md"]
```

```mermaid
sequenceDiagram
    participant R as Replica (deck)
    participant O as Owner (worker)
    R->>O: hello(stream, last_seq)
    alt journal covers last_seq
        O->>R: delta(last_seq+1 …) missing deltas only
    else journal trimmed or last_seq = 0
        O->>R: snapshot(seq, payload)
        O->>R: delta(seq+1 …) live
    end
```

The central idea: recursive composition of typed deltas — a delta op is a path plus one typed op, apply walks the path and invokes the node's own op, so a tree of any depth syncs with no per-structure code. Example: path `[session, title]`, op `insert(0, "fix")`.

- SP-1: The owner is the single writer of a stream; replicas never write shared state.
- SP-2: Ops inside one delta batch apply strictly in order, each path interpreted against the state produced by earlier ops.
- SP-3: Apply is a pure function of `(state, batch)`; an implementation whose result depends on anything else is invalid.
- SP-4: Type definitions and apply logic live in one shared Rust crate both sides use.
- SP-5: No cross-stream ordering exists; streams are fully independent.
- SP-6: Within one stream, `seq` increments by exactly 1 per delta, giving a total order.
- SP-7: This spec supersedes the wire model of [../../architecture/02-sync.md](../../architecture/02-sync.md); the `Ack` flow control is dropped because backpressure belongs to the rpc/QUIC layer.

## Messages

Framed on the channel per [03-rpc.md](03-rpc.md); exact encoding postcard per that spec.

| Message | Direction | Carries | Meaning |
|---|---|---|---|
| `hello(stream, last_seq)` | replica → owner | stream name (path-like string) + u64 | channel open; `0` means replica has nothing |
| `snapshot(seq, payload)` | owner → replica | watermark seq + full state tree | complete state at `seq` |
| `delta(seq, ops)` | owner → replica | u64 seq + op batch | consecutive seq per stream |
| `resync` | replica → owner | — | declares desync, requests fresh snapshot |

- SP-8: The channel instance is the stream: the replica opens the channel and `hello` names the stream the owner serves.
- SP-9: Concrete stream instances (workspace tree, terminal output, …) are registered by app and product specs, not here.

## Initial load and resume

- SP-10: The owner sends a snapshot, never history, when `last_seq = 0` or the journal has trimmed past `last_seq`.
- SP-11: After a snapshot, live deltas continue from watermark + 1.
- SP-12: The owner keeps a bounded journal of recent deltas covering a contiguous range `oldest..=tip`.
- SP-13: A reconnecting replica whose `last_seq` the journal covers receives only the missing deltas, no snapshot.
- SP-14: A `hello` with `last_seq` equal to the tip means the replica is caught up: the owner sends nothing and live deltas continue.
- SP-15: Correctness never depends on journal retention; the snapshot is the universal fallback.
- SP-16: Any seq gap or watermark mismatch makes the replica send `resync` and discard partial state; no repair beyond re-snapshot exists.
- SP-17: When the owner emits a snapshot at watermark W it discards queued or unsent deltas with `seq ≤ W` for that replica.
- SP-18: The replica ignores any `delta` with `seq` at or below its currently applied watermark.

## Typed delta model

State is a tree of typed nodes; primitive types v1 are `number` (f64), `string`, `list`, `map`, `object` (object = fixed-schema record; map = dynamic keys).

| Type | Delta ops | Index/key meaning | Invalid cases |
|---|---|---|---|
| number | `set(v)` | — | NaN payload → corruption → desync |
| string | `set(v)`, `insert(at, text)`, `delete(at, len)` | `at` = byte offset | offset off a UTF-8 char boundary or out of range → corruption → desync |
| list | `insert(idx, v)`, `remove(idx)`, `set(idx, v)` | `idx` = position after earlier ops in batch | out of range → corruption → desync |
| map | `set(key, v)`, `remove(key)` | `key` = dynamic key | removing an absent key is corruption → desync |
| object | `set(field, v)` | `field` = fixed schema field | unknown field → corruption → desync |

| Change in `{sessions: map{ "s1": {tabs: list[ {title, …} ]}}}` | Emitted op | Forbidden instead |
|---|---|---|
| `title` of tab `0` of `"s1"` becomes `"new"` | path `["sessions", "s1", "tabs", 0]` + object op `set("title", "new")` | `set` replacing `"s1"` or `sessions` |

- SP-19: A delta op is a path from the tree root plus one typed op; apply walks the path and invokes the target node's op.
- SP-20: A path is an ordered list of tagged segments, each a string key (object field or map key) or a numeric index (list position).
- SP-21: A path segment resolving to no node (absent map key or out-of-range list index mid-path) is corruption → desync.
- SP-22: A type mismatch at a path, wrong segment kind for the node it descends into or wrong op for the target node, is corruption → desync.
- SP-23: Each delta op addresses the deepest node that fully contains the change, because delta size is the bandwidth cost of sync.
- SP-24: A `set` replacing a larger subtree is valid only when that subtree is genuinely replaced wholesale.
- SP-25: Op payloads (`v` in `set`/`insert`) encode a complete subtree in the same serialized form as snapshot content.
- SP-26: A batch applies atomically: if any op is corrupt the whole batch is void, no partial application survives, and the replica desyncs.
- SP-27: Moving a subtree is `remove` plus `insert` in one batch, ordered by the batch rule; no dedicated move op exists in v1.

## Boundedness

- SP-28: Every node type's state must be bounded, and the owning stream type trims inside its own deltas, e.g. a scrollback list drops old entries as list `remove` ops.
- SP-29: The owner must emit trimming ops so the snapshot payload always fits `MAX_SNAPSHOT_BYTES`; violating this is an owner bug, not a replica fault.
- SP-30: `MAX_SNAPSHOT_BYTES` is at most `MAX_FRAME_LEN` of [03-rpc.md](03-rpc.md); no chunking exists in v1.
- SP-31: Specific bounds belong to app-level specs, not here.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `JOURNAL_LEN` | max deltas retained per stream for resume | code const |
| `MAX_BATCH_OPS` | max ops in one delta batch | code const |
| `MAX_SNAPSHOT_BYTES` | largest accepted snapshot payload | code const |

## Invariants

- INV-SP-1: After applying the same snapshot and delta sequence, owner and replica hold identical state. TBD: which test proves this?
- INV-SP-2: A replica resumed from journal-only deltas reaches the same state as one resumed from snapshot. TBD: which test proves this?
- INV-SP-3: Snapshot size stays within `MAX_SNAPSHOT_BYTES` under bounded trimming. TBD: which test proves this?

## Open questions

- TBD: how does the type set version or extend — new primitive types, or collaborative types like Doc, in later versions?
