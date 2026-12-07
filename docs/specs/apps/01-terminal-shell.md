# App: terminal shell

Status: draft
Owns: the design and implementation contract of the built-in terminal app.

Abstract: the terminal app runs one login shell in a PTY on a worker and syncs the screen to decks. Process spawning, operations, and lifecycle follow [../app_sdk/03-process.md](../app_sdk/03-process.md). State syncs as a typed-delta tree per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), and input travels as rpc per [../core/03-rpc.md](../core/03-rpc.md).

- UX: `docs/specs/ui/02-workspace.md`.
- Crate: `crates/apps/terminal`.

```mermaid
flowchart LR
    viewer["viewer"] -- "rpc: input / resize" --> runner["runner"]
    runner -- "PTY write / resize" --> shell["shell ($SHELL -l)"]
    shell -- "PTY output" --> vt["VT emulator"]
    vt -- "screen + scrollback" --> viewer
```

| Item | Value |
|---|---|
| Id | `dev.lattice.terminal` |
| Kind | `terminal` |
| Spawn | one template: `argv = ["$SHELL", "-l"]` per [../app_sdk/03-process.md](../app_sdk/03-process.md) |
| Params | `cwd`, `cols`, `rows` (zero or absent = 80 × 24) |
| State | `screen` (rows, cursor, size, title), `scrollback` |
| Errors | `no_shell`, `bad_size` |

1. The shell starts in the default working directory of [../app_sdk/03-process.md](../app_sdk/03-process.md).
2. The runner ends the instance when the shell exits (`exit`, `Ctrl-D`, crash), and the pane closes.
3. A process started by hand inside the shell belongs to this instance, and no other app attaches to it.
4. The runner holds the VT emulator as private memory outside the synced state tree.
5. v1 serves trusted built-ins, so the app declares no permissions.

## Actions

Declared in `src/api.rs` (`TerminalApi`). Input intent reaches the runner as rpc calls per [../core/03-rpc.md](../core/03-rpc.md).

| Action | Request | Result | Behavior |
|---|---|---|---|
| `input` | `Input{bytes}` | `()` | Writes keystrokes or paste to the shell; the echo comes back as output |
| `resize` | `Resize{cols, rows}` | `Size` | Resizes the emulator and the PTY, and returns the size now in effect |

| Error | Wire code | Raised when |
|---|---|---|
| `NoShell` | `no_shell` | The shell has exited; input has nowhere to go |
| `BadSize` | `bad_size` | A size of zero |

## Params

`TermParams` in `src/api.rs`:

| Field | Default | Meaning |
|---|---|---|
| `cwd` | empty | Working directory of the shell; empty means the default of [../app_sdk/03-process.md](../app_sdk/03-process.md) |
| `cols` | 80 (`DEFAULT_COLS`) | Columns until the first resize; a zero side falls back to the default |
| `rows` | 24 (`DEFAULT_ROWS`) | Rows until the first resize; a zero side falls back to the default |

## Clean points

1. `ESC[3J` processed outside the alternate screen and outside a synchronized update (`ESC[?2026h`) clears the synced scrollback.
2. It is a clean point only if the screen is blank right after it.
3. `ESC[3J` inside a synchronized update clears nothing.
4. The runner trims scrollback to keep the synced state tree bounded.

## Settings

One key: `dev.lattice.terminal.font_size`, int, 8–32, default 13, scope `user`, per [../app_sdk/settings.md](../app_sdk/08-settings.md).

## Open questions

- TBD: what is the default `shell`?
- TBD: must the emulator size match the PTY size the worker spawns with, and what params type does `app.toml` declare?
- TBD: does an empty explicit `cwd` override the project-root default (see [../app_sdk/03-process.md](../app_sdk/03-process.md))?
- TBD: what are the scrollback row cap and the trim policy?
- TBD: does the app lose emulator modes (cursor keys, bracketed paste, title) across a trim, and is a resize nudge after restore enough?
- TBD: does terminal copy and paste use the clipboard contract of [../app_sdk/09-clipboard.md](../app_sdk/09-clipboard.md)?
