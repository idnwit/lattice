# lattice-proc-client

Safe local Unix-socket client of the `latticed-proc` protocol in
`docs/specs/operations/07-latticed-proc.md`. It resolves the runtime socket
path (LP-8), performs the `Hello` handshake (LP-18), encodes requests and
decodes replies through `lattice-proc-ipc`, and reads journal subscriptions
with bounded event buffers.

## Quick start

```rust,no_run
use std::path::Path;

use lattice_proc_client::{default_socket_path, ProcClient};
use lattice_proc_ipc::Request;

# fn example(data_dir: &Path) -> Result<(), lattice_proc_client::ClientError> {
let path = default_socket_path(data_dir);
let mut client = ProcClient::connect(&path)?;
let journals = client.list()?;
drop(journals);
# Ok(())
# }
```

## Design

- [`ProcClient`] is one nonblocking Unix-socket connection with a bounded
  pending-event queue. Request helpers (`open`, `spawn`, `list`, `trim`,
  `input`, `resize`, `signal`, `drop_journal`, `close`, `wait`) send one
  frame and await its reply with a request deadline.
- `send_ordered` sends a no-reply `Resize` or `Signal` followed by a `List`
  probe in one write so callers can observe the result on the same ordered
  connection; `poll_reply` reads its asynchronous replies.
- `subscribe` sends a subscription request without a reply; `poll_events`
  then drains streamed `Entry` and `Gap` replies without blocking. A full
  event queue leaves bytes unread in the socket, pausing delivery.
- Malformed frames are connection-fatal and return `ClientError::Protocol`;
  daemon `Error` replies map to `ClientError::Daemon` with the stable wire
  code and message.
- [`default_socket_path`] applies LP-8: an absolute `XDG_RUNTIME_DIR` selects
  `$XDG_RUNTIME_DIR/lattice/proc.sock`; otherwise `<data_dir>/run/proc.sock`.

## Non-goals

- The daemon, its journal state machine, and PTY behavior live in
  `latticed-proc` and `lattice-proc-state`.
- Process templates, transaction semantics, and app event mediation belong in
  `lattice-proc-host`.
