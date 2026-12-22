# lattice-proc-host

Daemon-backed process host adapter between the WASM runner engine and
`latticed-proc` (`docs/specs/app_sdk/03-process.md`,
`docs/specs/app_sdk/15-wasm-runtime-host.md`). It owns one transaction
adapter implementing `lattice_wasm_engine::ProcessHost`, template validation
and host-side expansion, replay table mapping, and the per-journal daemon
subscription service.

## Quick start

```rust,no_run
use std::path::Path;

use lattice_proc_host::{DaemonProcessHost, ProcHostConfig, SpawnTemplate};

# fn example(socket: &Path, iid: &str) -> Result<(), Box<dyn std::error::Error>> {
let templates = vec![SpawnTemplate::try_new(
    "shell".to_owned(),
    vec!["$SHELL".to_owned(), "-l".to_owned()],
    Vec::new(),
).expect("valid template")];
let config = ProcHostConfig::try_new(
    socket.to_path_buf(),
    iid.to_owned(),
    templates,
    "/tmp".to_owned(),
    "/bin/sh".to_owned(),
    None,
)?;
let host = DaemonProcessHost::new(config)?;
# let _ = host;
# Ok(())
# }
```

## Design

- [`DaemonProcessHost`] implements
  [`ProcessHost`](lattice_wasm_engine::ProcessHost): calls record effects and
  reserve `ProcRef`s (PR-64); `commit_transaction` executes daemon effects in
  call order for live transactions, verifies mapped records for replay
  transactions, and never executes effects in discard/abort mode (WH-56,
  WH-57, WH-65, PR-65).
- A `process-event` transaction, marked by `reserve_input`, leaves
  `PROC_INPUT_RESERVE_BYTES` of each input queue free (PR-45).
- Committed `Write`, `Resize`, and `Signal` effects run in call order on one
  off-owner writer thread. It keeps one ordered daemon connection per
  process, sends at most one `Input` frame per process awaiting `InputAck`
  (PR-45, PR-46, LP-35), and probes `Resize`/`Signal` with `List` on that same
  connection so daemon dispatch order matches effect order (PR-48). A daemon
  `Error` fails that process's remaining input queue, and the writer exits
  promptly when the host drops even with an unacknowledged `Input`.
- [`SpawnTemplate`] validates PR-41/PR-42 fields. Expansion replaces exact
  `$SHELL` argv entries and injects `SHELL`, `TERM`, `COLORTERM`, and
  `LATTICE_INSTANCE_ID` (LP-33).
- [`ProcService`] owns the startup control connection, reads retained journal
  snapshots with bounded buffers, and forwards live journal entries from
  bounded subscription threads as [`ProcMessage`] values. A full bounded queue
  pauses socket reads; connection loss reports `Disconnected`.
- Snapshot and entry types are neutral over `lattice-proc-ipc`; the runtime
  composes them with the app host.

## Non-goals

- App state trees, runner transactions, and app-host failure policy live in
  `lattice-app-host` and `lattice-app-runtime`.
