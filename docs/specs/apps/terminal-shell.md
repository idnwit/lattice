# App: terminal shell

Status: draft
Owns: the design and implementation contract of the built-in terminal app.
App model: [../../architecture/06-apps.md](../../architecture/06-apps.md). Shared tree contract: [../core/02-sync-protocol.md](../core/02-sync-protocol.md). UX: [../ui/workspace.md](../ui/workspace.md). Crate: `crates/apps/terminal`.

## Design

The terminal app runs one login shell in a PTY on a worker and syncs the screen to decks.

```
viewer ── input / resize ──▶ runner ── PTY write / resize ──▶ shell ($SHELL -l)
  ▲                            │
  └── screen + scrollback ◀────┴── VT emulator ◀── PTY output
```

| Item | Value |
|---|---|
| Id | `dev.lattice.terminal` |
| Kind | `terminal` |
| Spawn | one: `shell`, `argv = ["$SHELL", "-l"]` (fixed; `$SHELL` expands on the worker, fallback `/bin/sh`) |
| Params | `cwd` (empty = worker default `$HOME`), `cols`, `rows` (zero or absent = 80 × 24) |
| State | `screen` (rows, cursor, size, title), `scrollback` |
| Reducers | `input(bytes)`, `resize(cols, rows)` |
| Errors | `no_shell`, `bad_size` |
| Permissions | `pty_write`; `process_spawn` implied by `[[spawn]]` |

1. A shell created in a workspace session starts in that workspace folder ([../core/02-sync-protocol.md](../core/02-sync-protocol.md) › Shared UI state contract).
2. The runner ends the instance with `ctx.finish()` when the shell exits (`exit`, `Ctrl-D`, crash). The pane closes (06-apps.md › Instances rule 8).
3. A process started by hand inside the shell belongs to this instance. No other app attaches to it.
4. The runner may hold private memory outside the state (the VT emulator). Replay rebuilds it.

## Details

### Reducers

Declared in `src/api.rs` (`TerminalApi`). Append-only: the action tag is the declaration order.

| Reducer | Request | Result | Behavior |
|---|---|---|---|
| `input` | `Input{bytes}` | `()` | Writes keystrokes or paste to the shell. Never stored; the echo comes back as output |
| `resize` | `Resize{cols, rows}` | `Size` | Resizes the emulator and the PTY. Returns the size now in effect |

| Error | Wire code | Raised when |
|---|---|---|
| `NoShell` | `no_shell` | The shell has exited; input has nowhere to go |
| `BadSize` | `bad_size` | A size of zero |

### Params

`TermParams` in `src/api.rs`:

| Field | Default | Meaning |
|---|---|---|
| `cwd` | empty | Working directory of the shell; empty means the host's default (`$HOME`) |
| `cols` | 80 (`DEFAULT_COLS`) | Columns until the first resize; a zero side falls back to the default |
| `rows` | 24 (`DEFAULT_ROWS`) | Rows until the first resize; a zero side falls back to the default |

### Clean points

1. `ESC[3J` processed outside the alternate screen and outside a synchronized update (`ESC[?2026h`) clears the synced scrollback (06-apps.md › Clean points).
2. It is a clean point only if the screen is blank right after it. `ESC[3J` inside a synchronized update clears nothing.
3. A runner that never trims relies on the journal budget; restore then ends `degraded`.

### Settings

One registered key: `dev.lattice.terminal.font_size`, int, 8–32, default 13, scope `user` (06-apps.md › Manifest).

### Open questions

- TBD: default `shell` (open question)?
- TBD: must the emulator size match the PTY size `latticed-proc` spawns with; params type set in `app.toml` is TBD (06-apps.md › Manifest)?
- TBD: scrollback holds at most 10,000 rows; past that it keeps the newest 5,000, since `List` cuts only from the end (06-apps.md › Clean points)?
- TBD: does the app lose emulator modes (cursor keys, bracketed paste, title) across a trim; is a resize nudge after restore enough?
- TBD: which capability or permission covers clipboard copy and paste in the terminal view?
