# lattice-proc-wire

The byte layer of the local IPC between `latticed` and `latticed-proc`: frames and TLV fields.

## Responsibilities

- Splits a byte stream into frames ([`FrameDecoder`]) and bounds them ([`MAX_FRAME_LEN`]).
- Writes a frame's TLV fields ([`Payload`]) and reads them back ([`Fields`]).

Not responsible for:

- Messages, type codes, tags and ids: `lattice-proc-ipc` defines them on top of this crate.
- Socket I/O: it is sans-IO. The daemons own the sockets.
- Anything beyond std: `latticed-proc` links this crate (`.rules/architecture.md`, forbidden edges).

## Design

Owner spec: `docs/architecture/04-worker.md` › Local IPC.

| Item | Role |
|---|---|
| [`FrameDecoder`] | Incremental frame splitter for a byte stream. |
| [`Frame`] | One frame: its type code and TLV payload. |
| [`Payload`] | Builds a TLV payload, then frames it or nests it in another field. |
| [`Fields`] | The fields of one payload: last copy, every copy, fixed-size integers. |
| [`FrameError`] | The errors that end a connection or fail a message. |

Frame: `u32 len | u16 type | u16 flags | TLV payload (u16 tag, u32 len, bytes)`. Integers are
big-endian. `len` counts the payload only. Flags are written as 0.

## Usage

```rust
use lattice_proc_wire::{Fields, FrameDecoder, Payload};

let mut wire = Vec::new();
Payload::new().u16(0x01, 1).bytes(0x02, b"x").frame(0x8001, &mut wire);
let mut dec = FrameDecoder::new();
dec.push(&wire);
let frame = dec.next_frame()?.expect("one whole frame");
let fields = Fields::of(&frame)?;
assert_eq!((frame.msg_type(), fields.u16(0x01)?), (0x8001, 1));
# Ok::<(), lattice_proc_wire::FrameError>(())
```

## Errors

[`FrameError`] gives a stable code ([`FrameError::code`]): `ipc.too_long`, `ipc.truncated`,
`ipc.missing_tag`, `ipc.bad_value`. The codes keep their `ipc.` prefix: they reach logs and
`Error` replies of proc IPC v1.

## Invariants

- No panic on any bytes: every length is checked before it is used.
- A frame above [`MAX_FRAME_LEN`] is `TooLong`; framing is then lost and the connection ends.
- The layout is frozen with proc IPC v1. Its golden fixtures live in `lattice-proc-ipc`.
