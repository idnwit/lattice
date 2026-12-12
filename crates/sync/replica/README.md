# lattice-sync-replica

Sans-IO deterministic replica engine of the Lattice sync platform. It implements
the replica side of `docs/specs/core/04-sync-resume.md`: the phase machine
(`Idle` / `AwaitingSnapshot` / `Live` / `ResyncPending`), watermark tracking,
snapshot adoption, atomic delta application, desync detection, and the bounded
resync state machine.

One engine instance is a persistent stream subscription: it survives individual
channels and retains confirmed state, incarnation, and watermark across closes,
resets, and failures, echoing them in every fresh `hello` so a journal-covering
owner answers with missing deltas only (SP-13, SP-72). The engine owns no
socket, task, clock, randomness, or storage I/O. A host opens channels, feeds
raw frames in transport order, pulls outbound actions, and performs the actual
send, reset, close, and failure reporting.

## Quick start

```rust
use lattice_sync_replica::{Phase, Replica, ReplicaConfig, ReplicaInput, ReplicaOutput};
use lattice_sync_state::Registry;
use lattice_sync_wire::SyncMessage;

let mut replica = Replica::new(ReplicaConfig {
    stream: "/workspace".to_owned(),
    schema_version: 1,
    registry: Registry::new(),
})
.expect("valid stream name");

replica.handle(ReplicaInput::ChannelOpened);
assert_eq!(
    replica.poll_output(),
    Some(ReplicaOutput::Send(SyncMessage::Hello {
        stream: "/workspace".to_owned(),
        incarnation: 0,
        schema_version: 1,
        last_seq: 0,
    }))
);
assert_eq!(replica.phase(), Phase::AwaitingSnapshot);
```

## Design

- [`Replica`] is a pull-model sans-IO state machine. [`ReplicaInput`] events
  drive it; [`ReplicaOutput`] actions are pulled with `poll_output`. All
  ordering derives from input order; no clocks, randomness, or I/O traits.
- Construction validates the stream name (SP-83 through SP-85) and, for
  [`Replica::with_confirmed`], the confirmed state against the registry and a
  nonzero incarnation (SP-100). `with_confirmed` is the journal-resume entry
  point: the first `hello` already echoes the retained incarnation and
  watermark, and contiguous deltas apply without any snapshot.
- Wire strictness is exact: malformed, non-canonical, trailing, or
  unknown-variant bytes and wrong-direction messages (`hello`, `resync` at the
  replica) are incompatible-peer violations and produce
  [`ReplicaOutput::Reset`] — never a resync, because resync cannot repair them.
- A snapshot is acceptable in every active phase (SP-35, SP-99): it replaces
  confirmed state, incarnation, and watermark — including downward — and moves
  the phase to `Live`. Oversized payloads (`MAX_SNAPSHOT_BYTES` = 1,048,512),
  non-canonical or invalid state trees, and incarnation `0` (SP-100) are
  corruption and desync, never a reset.
- Deltas apply atomically and only contiguously: `seq` at or below the
  watermark is ignored (SP-18), `seq == watermark + 1` decodes and applies the
  batch all-or-nothing, and any gap is desync. A delta while no confirmed state
  exists is corruption (SP-111) because `last_seq = 0` must be answered by a
  snapshot.
- Desync sends one `resync` and enters `ResyncPending`, which ignores every
  delta (SP-65); duplicate triggers never resend (SP-66). A resync attempt
  completes when any snapshot arrives (SP-112): a valid apply resets the
  consecutive counter, a corrupt snapshot permits one further `resync` up to
  `RESYNC_MAX_ATTEMPTS` = 3 per channel, and exhausting the budget yields
  [`ReplicaOutput::Failed`] — close the channel and fail the stream. v1 has no
  resync timeout (SP-113): a silent owner leaves the replica in
  `ResyncPending` until the channel ends.
- Failure is terminal for the subscription (SP-115): once failed, the engine
  latches — [`Replica::is_failed`] is `true` and every further
  `ChannelOpened` is ignored, so the failed subscription never reopens.
  Recovery is creating a fresh subscription, never reopening the failed one:
  [`Replica::state`] and [`Replica::resume_point`] remain readable on the
  failed engine for presentation and for seeding a fresh
  [`Replica::with_confirmed`] subscription that retries explicitly.
- `ChannelOpened` while a channel is already open is a deterministic no-op —
  it never emits a second `hello`. A fresh channel requires a `ChannelClosed`
  first.
- A channel close drops pending `Send` outputs, which belong to the dead
  channel, but never swallows terminal outputs: `Reset` and `Failed` are host
  instructions and stay observable through `poll_output` even when the host
  delivers `ChannelClosed` before draining them.
- The last confirmed state is never discarded on desync, close, reset, or
  failure; only a valid snapshot replaces it (SP-16). [`Replica::state`]
  presents it throughout, and [`Replica::resume_point`] is the durable position
  a host persists for SP-72.

## Errors

Only constructor input is fallible: [`ReplicaError`] covers invalid stream
names, zero confirmed incarnations, and invalid confirmed state, with stable
`code()` strings. Peer behavior is never a local error — it surfaces as
`Reset`, a `resync` send, or `Failed`.
