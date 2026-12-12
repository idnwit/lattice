# App: terminal shell

Status: draft
Owns: the design and implementation contract of the built-in terminal app.

Abstract: the terminal app runs one login shell in a PTY on a worker and syncs the visible screen to decks. Its screen state is the `GridScreen` domain type of [01-terminal-gridscreen.md](01-terminal-gridscreen.md). Process behavior follows [../app_sdk/03-process.md](../app_sdk/03-process.md), state syncs per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), and intent travels as rpc per [../core/03-rpc.md](../core/03-rpc.md).

```mermaid
flowchart LR
    viewer["viewer"] -- "rpc: key / paste / mouse / resize" --> runner["runner"]
    runner -- "PTY bytes" --> shell["shell ($SHELL -l)"]
    shell -- "PTY output" --> emulator["terminal emulator"]
    emulator -- "GridPatch" --> screen["GridScreen state"]
    screen -- "sync" --> viewer
    viewer -- "rpc: scrollback page" --> runner
```

| Item | Value |
|---|---|
| Id | `dev.lattice.terminal` |
| Kind | `terminal` |
| Instance mode | `pane` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) |
| Spawn | one template: `argv = ["$SHELL", "-l"]` per [../app_sdk/03-process.md](../app_sdk/03-process.md) |
| Params | `cwd`, `cols`, `rows` (zero or absent = 80 × 24) |
| Visual state | `screen`, a [01-terminal-gridscreen.md](01-terminal-gridscreen.md) domain node |
| Metadata state | `title`, `mouse_mode`, `scrollback_meta` |
| Errors | `no_shell`, `bad_size`, `bad_epoch` |

1. The shell starts in the default working directory of [../app_sdk/03-process.md](../app_sdk/03-process.md).
2. The runner ends the instance when the shell exits (`exit`, `Ctrl-D`, crash), and the pane closes.
3. A process started by hand inside the shell belongs to this instance, and no other app attaches to it.
4. The terminal emulator is runner-private memory and never enters synchronized state.
5. v1 serves trusted built-ins, so the app declares no permissions.

## State tree

1. The visual state is exactly the visible terminal screen.
2. Scrollback content, raw PTY output, and emulator internals are not synchronized state.
3. Metadata state is small and exists only for chrome, input behavior, and history paging.
4. The runner strips control characters from `title`.
5. The runner truncates `title` at `MAX_TITLE_BYTES` on a UTF-8 boundary.
6. This spec owns the schema of `/instances/<iid>/state` for app `dev.lattice.terminal`, and `hello` for that stream carries `schema_version` 1 per [../core/04-sync-state.md](../core/04-sync-state.md).
7. Every field in the state table below is required, and `clear` of any of them is corruption per sync rules.
8. No optional fields exist in schema version 1; additions append as optional fields in a later schema version.

| Field | Type | Meaning |
|---|---|---|
| `screen` | domain `GridScreen` | Visible screen per [01-terminal-gridscreen.md](01-terminal-gridscreen.md) |
| `title` | string | Window title set by the shell or a program |
| `mouse_mode` | `none`, `press`, `press_release`, `button_motion`, `any_motion` | Current mouse reporting mode |
| `scrollback_meta` | object | `{epoch, oldest_seq, next_seq}` of the private scrollback ring |

## Scrollback

1. Scrollback content lives in a bounded runner-private ring.
2. Rows entering scrollback receive stable increasing sequence numbers.
3. Alternate-screen rows never enter main-screen scrollback.
4. `ESC[3J` outside the alternate screen clears the ring and increments `epoch`.
5. `scrollback_meta` publishes the ring epoch and available sequence range, never row content.
6. Scrollback rows are immutable once written.
7. Scrollback rows use the canonical row encoding of [01-terminal-gridscreen.md](01-terminal-gridscreen.md).

| Action | Request | Result | Behavior |
|---|---|---|---|
| `scrollback_before` | `{epoch, before_seq, limit}` | rows with sequence numbers and `has_more` | Returns one older page in ascending sequence order |

8. The first page request uses `before_seq = next_seq`; older pages use the oldest sequence already received.
9. A stale `epoch` fails with `bad_epoch`; the viewer discards the page and rereads metadata.

| Constant | Meaning | Value |
|---|---|---|
| `MAX_SCROLLBACK_ROWS` | rows retained in the private ring | code const |
| `MAX_SCROLLBACK_PAGE` | rows returned by one scrollback call | code const |
| `MAX_TITLE_BYTES` | largest synced terminal title | code const |

10. `MAX_SCROLLBACK_PAGE` keeps every scrollback response within the rpc frame bound.

## Actions

Input intents are semantic. The runner encodes them into PTY bytes using current emulator modes.

| Action | Request | Result | Behavior |
|---|---|---|---|
| `key` | semantic key event | `()` | Encodes normal/application cursor and keypad modes correctly |
| `paste` | text | `()` | Wraps in bracketed-paste markers when that mode is active |
| `mouse` | semantic mouse event | `()` | Encodes using the active mouse mode and encoding |
| `resize` | `{cols, rows}` | `{cols, rows}` | Resizes emulator and PTY; the next screen patch is `replace` |

| Error | Wire code | Raised when |
|---|---|---|
| `NoShell` | `no_shell` | The shell has exited; input has nowhere to go |
| `BadSize` | `bad_size` | A size is zero or above the grid bound |
| `BadEpoch` | `bad_epoch` | A scrollback request names a stale epoch |

1. Echo and other output return as screen patches; the viewer never predicts them.
2. The viewer uses `mouse_mode` to choose local selection or terminal mouse input.
3. Mouse input received while `mouse_mode` is `none` is ignored.
4. A `resize` larger than the `GridScreen` bound returns `bad_size` and changes nothing.

## Recovery

1. Visible `GridScreen` state is not a complete emulator checkpoint.
2. A runner restart reconstructs emulator state from committed terminal state plus the process output tail or an app-declared emulator checkpoint, per [../app_sdk/03-process.md](../app_sdk/03-process.md#recovery-journal).
3. If the retained journal and checkpoint cannot reconstruct the exact screen, the instance enters `degraded` or `failed`; the terminal never invents replacement screen contents.
4. TBD: what is the terminal emulator checkpoint format and retained output-tail bound?

## Settings

One key: `dev.lattice.terminal.font_size`, int, 8–32, default 13, scope `user`, per [../app_sdk/07-settings.md](../app_sdk/07-settings.md).

## Open questions

- TBD: what is the default `shell`?
- TBD: does an empty explicit `cwd` override the project-root default?
- TBD: what are the exact semantic key and mouse event schemas?
- TBD: how does bracketed paste sanitize text containing the paste-end marker or control sequences?
- TBD: does terminal copy use the clipboard effect of [../app_sdk/08-effects.md](../app_sdk/08-effects.md)?
