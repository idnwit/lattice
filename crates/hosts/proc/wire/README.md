# lattice-proc-wire

TLV frame codec of the `latticed-proc` local IPC contract in
`docs/specs/operations/07-latticed-proc.md` (LP-15, LP-16). A frame is a
big-endian `u32 len` counting payload bytes only, `u16 type`, `u16 flags`,
then TLV fields of `u16 tag`, `u32 len`, and payload bytes. Pure bytes: no
I/O, no message semantics, no dependencies.

## Quick start

```rust
use lattice_proc_wire::{Fields, FrameDecoder, Payload, encode_frame};

let mut wire = Vec::new();
Payload::new()
    .u64(0x03, 7)
    .bytes(0x04, b"meta")
    .frame(0x0002, &mut wire)
    .expect("payload fits one frame");

let mut decoder = FrameDecoder::new();
decoder.push(&wire);
let frame = decoder.next_frame().expect("valid framing").expect("one frame");
assert_eq!(frame.msg_type(), 0x0002);
let fields = Fields::of(&frame).expect("valid TLV payload");
assert_eq!(fields.u64(0x03), Ok(7));
assert_eq!(fields.get(0x04), Some(&b"meta"[..]));

let mut raw = Vec::new();
encode_frame(0x0001, 0, &[], &mut raw).expect("empty payload fits");
assert_eq!(raw, [0, 0, 0, 0, 0, 1, 0, 0]);
```

## Design

- [`FrameDecoder`] is a sans-IO incremental splitter. [`FrameDecoder::push`]
  accepts socket reads of any size; [`FrameDecoder::next_frame`] returns
  `Ok(None)` until one entire frame is buffered and yields consecutive
  frames from one push. A declared payload above [`MAX_FRAME_LEN`] fails
  with [`FrameError::TooLong`]; the caller closes the connection.
- [`Fields`] parses a whole payload or nested TLV value. Unknown tags are
  kept in order and skipped by message decoders. [`Fields::get`] returns
  the last copy of a non-repeated tag; [`Fields::all`] yields every copy
  in order for repeated tags.
- [`Payload`] builds fields in call order; values are raw bytes or
  big-endian integer helpers. [`Payload::frame`] writes flags `0`.
- Every integer is big-endian. `len` bounds are checked before allocation
  and every split is checked, so decoding arbitrary bytes never panics.

## Non-goals

- Message types, tag assignments, and semantic validation: `lattice-proc-ipc`
  owns those on top of this crate.
- Sockets, buffering policy, and client lifecycle: the daemon adapter owns them.
