# lattice-proc-ipc

Local IPC between `latticed` and the frozen process daemon `latticed-proc`: ids and v1 messages.

## Responsibilities

- Encodes and decodes the v1 messages ([`Request`], [`Reply`]) as frames of `lattice-proc-wire`,
  and re-exports its frame types ([`FrameDecoder`], [`Frame`], [`FrameError`], [`MAX_FRAME_LEN`])
  so callers need one crate.
- Defines the ids both daemons share ([`JournalId`], [`ProcId`], [`Offset`], [`EntryKind`]).
- Names the per-user runtime dir and the socket path ([`runtime_dir`], [`default_socket_path`],
  [`SOCKET_ENV`]).

Not responsible for:

- Framing and TLV fields: `lattice-proc-wire`.
- Socket I/O: it is sans-IO. The daemons own the sockets.
- Anything beyond `lattice-proc-wire` and std: `latticed-proc` links this crate
  (`.rules/architecture.md`, forbidden edges).

## Design

Owner spec: `docs/architecture/04-worker.md` › Local IPC.

| Item | Role |
|---|---|
| [`Request`] / [`Reply`] | v1 messages; [`encode_request`], [`decode_request`], [`encode_reply`], [`decode_reply`]. |
| [`JournalId`], [`EntryKind`] | One journal per app instance; entries are process output and exits. |
| [`ProcId`], [`Offset`] | Process ids and journal offsets shared by both daemons. |
| [`FrameDecoder`], [`Frame`], [`FrameError`] | Re-exported from `lattice-proc-wire`: frame splitter, one frame, the errors that end a connection. |

Frame: `u32 len | u16 type | u16 flags | TLV payload (u16 tag, u32 len, bytes)`
(`lattice-proc-wire`). This crate owns the v1 type codes and the tag table.

Compatibility: `Hello{version, features}` comes first ([`PROTOCOL_VERSION`]). Unknown tags are
ignored. Unknown types get `Error{unsupported}`.

Additions since v1, all optional (`docs/architecture/14-proc-state.md`, D60): the
[`FEATURE_UPGRADE`] bit, the `proc_version` tag in the `Hello` reply (`latticed-proc`'s own version, not the
workspace version), the `Upgrade{path}`
request, the `Upgrading` reply, and [`ErrorCode::Upgrade`], sent only in answer to `Upgrade`.

## Usage

```rust
use lattice_proc_ipc::{FrameDecoder, Request, decode_request, encode_request};

let mut wire = Vec::new();
encode_request(&Request::List, &mut wire);
let mut dec = FrameDecoder::new();
dec.push(&wire);
let frame = dec.next_frame()?.expect("one whole frame");
assert_eq!(decode_request(&frame)?, Some(Request::List));
# Ok::<(), lattice_proc_ipc::FrameError>(())
```

## Errors

[`FrameError`] ends a connection. [`FrameError::code`] gives a stable code: `ipc.too_long`,
`ipc.truncated`, `ipc.missing_tag`, `ipc.bad_value`.

## Invariants

- v1 is frozen: v1 semantics never change; later versions only add optional tags.
- Golden v1 fixtures in `tests/fixtures` guard the format and are never regenerated
  (`.rules/verification.md`).
- The runtime dir is per user: `$XDG_RUNTIME_DIR/lattice`, else `$TMPDIR/lattice-<uid>`, else
  `/tmp/lattice-<uid>`. `$LATTICE_PROC_SOCK` overrides the socket path.
