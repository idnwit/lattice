# lattice-proc-ipc

Version 1 local IPC messages of `latticed-proc` per
`docs/specs/operations/07-latticed-proc.md` (LP-15 through LP-22) and the
process value types of `docs/specs/app_sdk/03-process.md` (PR-40). Messages
are `lattice-proc-wire` frames whose payload holds the TLV tags of the
specification table; every integer inside a TLV value is big-endian.

## Quick start

```rust
use lattice_proc_ipc::{JournalId, Offset, Reply, decode_reply, encode_reply};
use lattice_proc_wire::FrameDecoder;

let journal = JournalId::try_new(&[0x11; 16]).expect("16 raw iid bytes");
let reply = Reply::Gap { journal, new_start: Offset::new(4096) };
let mut wire = Vec::new();
encode_reply(&reply, &mut wire).expect("reply fits one frame");
let mut decoder = FrameDecoder::new();
decoder.push(&wire);
let frame = decoder.next_frame().expect("valid framing").expect("complete frame");
let decoded = decode_reply(&frame).expect("valid reply").expect("known reply type");
assert_eq!(decoded, reply);
```

## Design

- [`Request`] and [`Reply`] mirror the message table of LP-15 to LP-22.
  Unknown message types decode to `Ok(None)` so the daemon answers
  `Error{unsupported}`; malformed TLV, missing tags, wrong widths, invalid
  UTF-8, nonzero flags, and out-of-range values fail with
  `lattice_proc_wire::FrameError`.
- [`decode_request`] and [`decode_reply`] are strict on wire values but leave
  command semantics to the state core: `Open` budget and meta limits and
  `Spawn` journal, closing, slot, proc, epoch, template, argv, and size rules
  are checked by `lattice-proc-state`. `Hello` enforces LP-18 (`version = 1`,
  `features = 0`) through [`validate_hello`]. Repeated non-repeatable tags
  take the last copy; repeated tags (`argv`, `env`, journal records, process
  records) keep wire order.
- [`SpawnSpec`] carries the fields of request `0x0003`. [`JournalInfo`] and
  [`ProcessInfo`] carry the nested records of `Journals` and `List`. Journal
  records carry journals sorted byte-wise and process records ascending by
  proc; both encoders and decoders reject unsorted or duplicate records.
- [`ErrorCode`] maps the wire codes of LP-20 and [`ProcessError`] carries the
  app-facing conditions of PR-40; [`ProcRef`], [`ExitStatus`], [`Signal`],
  [`Size`], and [`EntryKind`] derive canonical postcard for journal records
  of PR-52.
- Golden v1 fixtures live under `tests/fixtures/`. They are never
  regenerated; v1 changes may only add optional tags or append-only types
  and tags.

## Non-goals

- Streaming fan-out, subscriptions, and daemon lifecycle: the daemon owns them.
- Journal storage and process-table rules: `lattice-proc-state` owns them.
- CKPT tags beyond v1: deferred with the rest of the R9 process work.
