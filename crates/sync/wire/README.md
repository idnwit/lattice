# lattice-sync-wire

`SyncMessage` postcard envelope codec of the Lattice sync protocol: the
exact variant and field order of SP-86 in
`docs/specs/core/04-sync-protocol.md`, strict canonical decoding, and
stream-name validation of SP-83 through SP-85. Pure data and bytes: no I/O,
no framing, no state-tree knowledge.

## Quick start

```rust
use lattice_sync_wire::{SyncMessage, decode_message, encode_message, validate_stream_name};

assert!(validate_stream_name("/workspace"));
let message = SyncMessage::Hello {
    stream: "/workspace".to_owned(),
    incarnation: 0,
    schema_version: 1,
    last_seq: 0,
};
let bytes = encode_message(&message);
let back = decode_message(&bytes).expect("encoding round-trips");
assert_eq!(back, message);
```

## Design

- [`SyncMessage`] is a plain data enum mirroring SP-86 exactly: variant
  order `hello` 0, `snapshot` 1, `delta` 2, `resync` 3, fields in spec
  order. Construction is unchecked; validation is the receiver's job.
- [`encode_message`] cannot fail: postcard serialization into an in-memory
  `Vec` is infallible for derived serde types.
- [`decode_message`] is strict by decode-then-reencode equality: malformed
  bytes, unknown variants, trailing bytes, and non-minimal varints all
  fail with [`SyncWireError::Decode`]. One error variant because every
  violation has one reaction — channel reset as incompatible peer.
- `payload` and `ops` are opaque bytes here. Their canonical encoding is
  owned by `docs/specs/core/04-sync-state.md`; this crate never depends on
  `lattice-sync-state`, keeping the envelope layer cycle-free.
- [`MAX_STREAM_NAME_BYTES`] is 256: generous for path-like names such as
  `/instances/<id>/state` — segments name instances and nodes, never user
  data — while keeping one `hello` frame far below `MAX_FRAME_LEN` of
  `docs/specs/core/03-rpc.md`.
- [`validate_stream_name`] implements SP-83, SP-84, and SP-85 exactly and
  stays a pure predicate: the owner decides the reaction (SP-85).

## Non-goals

- Frame length prefixing and transport: `lattice-rpc` owns framing.
- State-tree and op-batch decoding: `lattice-sync-state` owns payloads.
- Channel lifecycle, ordering, and resync logic: the `lattice-sync-owner`
  and `lattice-sync-replica` engines own protocol behavior.
