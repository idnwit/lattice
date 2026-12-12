# lattice-sync-owner

Sans-IO deterministic owner engine of the Lattice sync platform. It implements
the owner side of `docs/specs/core/04-sync-resume.md`: stream registration,
authoritative state application, bounded journals, snapshot and delta catchup,
live fanout, resync handling, and channel reset decisions.

The engine owns no socket, task, clock, randomness, or storage I/O. A host
opens channels, feeds decoded inputs in transport order, pulls outbound actions,
and performs the actual reset or send.

## Quick start

```rust
use lattice_sync_owner::{ChannelId, Owner, OwnerInput, OwnerOutput, StreamSpec};
use lattice_sync_state::{Node, Registry};
use lattice_sync_wire::SyncMessage;

let mut owner = Owner::new();
owner
    .register_stream(StreamSpec::memory(
        "/workspace",
        7,
        1,
        Node::Map(Default::default()),
        Registry::new(),
    ))
    .expect("valid registration");

let channel = ChannelId::new(1);
owner.open_channel(channel);
owner
    .handle(
        channel,
        OwnerInput::Message(SyncMessage::Hello {
            stream: "/workspace".to_owned(),
            incarnation: 0,
            schema_version: 1,
            last_seq: 0,
        }),
    )
    .expect("valid hello");

let Some((_, OwnerOutput::Message(SyncMessage::Snapshot { seq, .. }))) =
    owner.poll_outbound()
else {
    panic!("last_seq 0 starts with a snapshot");
};
assert_eq!(seq, 0);
```

## Design

- [`Owner`] is a pull-model sans-IO state machine. `poll_outbound` returns
  resets first, then catchup messages, then live messages; ordering uses
  `BTreeMap` keys, never hash iteration.
- [`StreamSpec`] carries the stream name, nonzero incarnation, schema version,
  initial state, schema registry, and journal storage boundary. Registration
  rejects invalid names, zero or reused incarnations, duplicate live names,
  and invalid initial state.
- [`JournalStore`] is object-safe, synchronous, deterministic, and `Send`.
  [`MemoryJournal`] is the memory-only R3 implementation behind that boundary
  (SP-88), storing canonical encoded op batches in a `BTreeMap`.
- `JOURNAL_LEN` is 1024 entries and `JOURNAL_BYTES` is 4 MiB. Byte accounting
  is exactly the sum of canonical encoded ops payload lengths (SP-102).
  Oldest-first eviction preserves contiguity and may empty the journal when
  one batch alone exceeds the byte bound (SP-103).
- `hello` selects exactly one catchup plan: snapshot fallback, journal-only
  missing deltas, or nothing when `last_seq` equals the tip. Live deltas then
  continue from the current tip.
- `resync` on a bound channel clears catchup and live queues, then queues one
  fresh snapshot at the current tip and incarnation. `resync` before `hello`,
  a second `hello`, a wrong-direction message, an unknown stream, or a schema
  mismatch queues [`OwnerOutput::Reset`].
- Live per-replica queues are bounded by `REPLICA_QUEUE_LEN` (256 messages)
  and `REPLICA_QUEUE_BYTES` (1 MiB of canonical ops payload bytes). Overflow
  resets only that replica's channel; catchup queues are structurally bounded
  by the journal and one snapshot.
- `MAX_SNAPSHOT_BYTES` is 1,048,512 bytes: RPC's 1 MiB frame payload minus
  64 bytes of conservative postcard `SyncMessage` envelope headroom.
- `apply` encodes each batch once, rejects encoded ops over
  `MAX_SNAPSHOT_BYTES` (SP-108), applies atomically through
  `lattice-sync-state`, journals the same bytes, advances
  the tip by exactly one, and fans the delta out to every bound channel.

## Errors

Registration and apply failures are [`OwnerError`], with stable `code()`
strings. Peer protocol violations are not local errors: they produce
[`OwnerOutput::Reset`] through `poll_outbound`. `SnapshotTooLarge` is an owner
bug because stream owners must trim state under the snapshot bound (SP-29).
