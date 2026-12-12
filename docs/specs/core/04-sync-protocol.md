# 04 — Sync protocol

Status: draft
Owns: owner-to-replica state replication: channel lifecycle, message model, ordering, failure classes.

Abstract: sync replicates state from one owner (the worker, for everything inside it) to replicas (decks). The owner→replica-only scope concerns state; `hello`/`resync` are channel control messages, not state writes. Upstream intent and actions are ordinary rpc calls owned by apps, not this spec.

Two child specs own the details: [04-sync-state.md](04-sync-state.md) owns the state tree, delta ops, and canonical encoding; [04-sync-resume.md](04-sync-resume.md) owns the journal, snapshots, replica phases, resync, and boundedness.

The protocol frames four message types on one binary channel of [03-rpc.md](03-rpc.md); one channel carries exactly one sync stream, no multiplexing. State is a tree of universal primitive or app-owned domain nodes; no Log/State/Series/Doc stream-kind distinction exists.

```mermaid
flowchart TB
    sync["sync: hello / snapshot / delta / resync — this spec"] -->|framed on| rpc["rpc: binary channel, framing, postcard — 03-rpc.md"]
```

```mermaid
sequenceDiagram
    participant R as Replica (deck)
    participant O as Owner (worker)
    R->>O: hello(stream, incarnation, schema_version, last_seq)
    alt journal covers last_seq in incarnation
        O->>R: delta(last_seq+1 …) missing deltas only
    else incarnation mismatch, journal trimmed, or last_seq = 0
        O->>R: snapshot(seq, incarnation, payload)
        O->>R: delta(seq+1 …) live
    end
```

The central idea: recursive composition of typed deltas — a delta op is a path plus one typed op, apply walks the path and invokes the node's own op. Example: path `[session, title]`, op `insert(0, "fix")`.

## Ordering and authority

- SP-1: The owner is the single writer of a stream; replicas never write shared state.
- SP-2: Ops inside one delta batch apply strictly in order, each path interpreted against the state produced by earlier ops.
- SP-3: Apply is a pure function of `(state, batch)`; an implementation whose result depends on anything else is invalid.
- SP-4: Type definitions and apply logic are shared by owner and replica implementations.
- SP-5: No cross-stream ordering exists; streams are fully independent.
- SP-6: Within one stream, `seq` increments by exactly 1 per delta, giving a total order.
- SP-7: This spec supersedes the wire model of [../../architecture/02-sync.md](../../architecture/02-sync.md); the `Ack` flow control is dropped because backpressure belongs to the rpc/QUIC layer.

## Messages

Framed on the channel per [03-rpc.md](03-rpc.md); exact encoding postcard per that spec.

| Message | Direction | Carries | Meaning |
|---|---|---|---|
| `hello(stream, incarnation, schema_version, last_seq)` | replica → owner | stream name + u64 + u32 + u64 | channel open; `last_seq` = highest contiguous applied seq in `incarnation`, `0` = nothing applied |
| `snapshot(seq, incarnation, payload)` | owner → replica | watermark seq + owner incarnation + full state tree | complete state at `seq` in `incarnation` |
| `delta(seq, ops)` | owner → replica | u64 seq + op batch | consecutive seq per stream |
| `resync` | replica → owner | — | declares desync, requests fresh snapshot |

- SP-8: The channel instance is the stream: the replica opens the channel and `hello` names the stream the owner serves.
- SP-9: Concrete stream instances (workspace tree, terminal output, …) are registered by app and product specs, not here.
- SP-32: Stream names are path-like `/`-separated segments, unique per owner while live.
- SP-33: A stream is live while its owning instance or worker scope lives; ending that owner ends the stream by closing the channel.
- SP-83: A stream name is exactly one leading `/` followed by one or more non-empty segments joined by single `/` characters, with no trailing slash.
- SP-84: A stream-name segment is lowercase ASCII letters, digits, `-`, and `_`, starting with a letter or digit.
- SP-85: A stream name is at most `MAX_STREAM_NAME_BYTES` long, and a `hello` violating SP-83, SP-84, or this bound resets the channel as an incompatible peer.
- SP-95: The `incarnation` of a `snapshot` is the owner's current stream incarnation at emission.
- SP-96: A valid snapshot is the only way a replica learns or adopts an incarnation.
- SP-97: A `delta` carries no incarnation because continuity is established per channel and channels are never reused.
- SP-98: Incarnation `0` in a replica `hello` means the replica holds no confirmed incarnation.

## Wire encoding

- SP-86: Channel messages encode as enum `SyncMessage` with exactly these variants in this order — `0 = hello { stream: string, incarnation: u64, schema_version: u32, last_seq: u64 }`, `1 = snapshot { seq: u64, incarnation: u64, payload: bytes }`, `2 = delta { seq: u64, ops: bytes }`, `3 = resync` — normative byte-for-byte for independent implementations.
- SP-101: Canonical postcard means minimal varints and no trailing bytes, and a non-canonical encoding is malformed and resets the channel.
- SP-87: The `payload` of `snapshot` is the canonical encoding of the state tree and the `ops` of `delta` the canonical encoding of the op batch, both per [04-sync-state.md](04-sync-state.md).

| Constant | Meaning | Value |
|---|---|---|
| `MAX_STREAM_NAME_BYTES` | largest stream name in bytes | code const |

## Failure classes

| Class | Triggers | Reaction |
|---|---|---|
| corruption → desync | seq gap, watermark mismatch, invalid op, type mismatch, bad domain patch | replica sends `resync`; fresh snapshot repairs — [04-sync-resume.md](04-sync-resume.md) |
| incompatible peer → channel reset | malformed postcard, unknown enum variant, wrong-direction message, unknown stream, schema mismatch | receiver resets the channel; resync cannot help |

- SP-69: Desync is a soft failure always recoverable by resync; a channel reset is a hard failure that ends the channel.
- SP-70: The v1 wire model carries no hash or signature chain: wire integrity relies on the reliable transport of [02-reliable.md](02-reliable.md) plus deterministic apply (SP-3).
- SP-71: Storage integrity of journals and snapshots on disk is outside the scope of sync.
- SP-72: The replica retains the stream incarnation with its watermark and echoes both in `hello`.

## Details

| Concern | Owning spec |
|---|---|
| node types, paths, delta ops, schema identity, canonical encoding, per-node bounds | [04-sync-state.md](04-sync-state.md) |
| journal, snapshot consistency, replica phases, resync state machine, boundedness, invariants | [04-sync-resume.md](04-sync-resume.md) |
