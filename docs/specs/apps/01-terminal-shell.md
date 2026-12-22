# App: terminal shell

Status: draft
Owns: the design, state schema, lifecycle, scrollback boundary, and implementation contract of the built-in terminal app.

Abstract: the terminal app runs one login shell in a PTY on a worker and syncs the visible screen to decks. Its screen state is the `GridScreen` domain type of [01-terminal-gridscreen.md](01-terminal-gridscreen.md). Process behavior follows [../app_sdk/03-process.md](../app_sdk/03-process.md), state syncs per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), and intent travels as rpc per [../core/03-rpc.md](../core/03-rpc.md). Exact action wire schemas live in [01-terminal-shell-rpc.md](01-terminal-shell-rpc.md).

```mermaid
flowchart LR
    viewer["viewer"] -- "rpc: key / paste / mouse / resize" --> runner["runner"]
    runner -- "PTY bytes" --> shell["shell ($SHELL -l)"]
    shell -- "PTY output" --> emulator["terminal emulator"]
    emulator -- "GridPatch" --> screen["GridScreen state"]
    screen -- "sync" --> viewer
    viewer -- "rpc: scrollback query" --> runner
```

| Item | Value |
|---|---|
| Id | `dev.lattice.terminal` |
| Kind | `terminal` |
| Instance mode | `pane` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) |
| Spawn | one template `name = "shell"`, `argv = ["$SHELL", "-l"]`, `env = []` per [../app_sdk/03-process.md](../app_sdk/03-process.md) and PR-41 |
| Params | `cwd`, `cols`, `rows`; v1 uses empty params and 80 × 24 |
| Visual state | `screen`, a [01-terminal-gridscreen.md](01-terminal-gridscreen.md) domain node |
| Metadata state | `title`, `mouse_mode`, `alternate_screen`, `wrap_widths`, `clipboard_seq`, `scrollback_meta` |
| Errors | `no_shell`, `bad_size`, `bad_epoch`, `bad_request` |

1. The shell starts in the project root per PR-10 of [../app_sdk/03-process.md](../app_sdk/03-process.md).
2. The process host resolves `$SHELL` to the worker login shell and falls back to `/bin/sh` per PR-8.
3. When `cwd` is present in later param encodings it is a non-empty relative path confined to the project root.
4. `cols` and `rows` of zero or absent use the default 80 × 24, and explicit nonzero sizes must fit the grid bounds.
5. Schema/ABI v1 passes zero init param bytes per WA-17 of [../app_sdk/15-wasm-runtime-wit.md](../app_sdk/15-wasm-runtime-wit.md), so v1 starts at project root and 80 × 24.
6. Explicit `cwd` parameter syntax and empty-value semantics follow [../app_sdk/03-process.md](../app_sdk/03-process.md).
7. The terminal emulator is runner-private memory and never enters synchronized state.
8. The app declares its required `[[spawn]]`, `[settings.font_size]`, and `queries` sections in the package manifest.

## State tree
The instance state stream is `/instances/<iid>/state` with `hello.schema_version` 1 per [../app_sdk/11-instance-directory.md](../app_sdk/11-instance-directory.md) and [../core/04-sync-state.md](../core/04-sync-state.md).

1. The root is a primitive object node with type name exactly `terminal_state`.
2. It holds four fields plus all of `alternate_screen`, `wrap_widths`, and `clipboard_seq` or none, per IDR-32.
3. The schema-version-1 registry registers object schemas `terminal_state` and `terminal_scrollback_meta` plus one whole-tree validator.

| Field | Type | Meaning |
|---|---|---|
| `screen` | domain `dev.lattice.terminal.grid_screen` version `2` | Visible screen per [01-terminal-gridscreen.md](01-terminal-gridscreen.md) |
| `title` | string | Window title set by the shell or a program |
| `mouse_mode` | string | One of `none`, `press`, `press_release`, `button_motion`, `any_motion` |
| `alternate_screen` | bool | Whether the alternate screen is shown |
| `wrap_widths` | list of numbers | One per screen row: the wrap width of TV-47 in [01-terminal-copy.md](01-terminal-copy.md) |
| `clipboard_seq` | number | Count of accepted clipboard writes per [01-terminal-copy.md](01-terminal-copy.md) |
| `scrollback_meta` | object `terminal_scrollback_meta` | Required integer fields `epoch`, `oldest_seq`, `next_seq` |

4. `clipboard_seq` and each `scrollback_meta` field are finite integer-valued numbers in `0..=9,007,199,254,740,991`, with `oldest_seq <= next_seq`.
5. The validator rejects wrong types or names, missing or unknown fields, invalid domain versions, out-of-vocabulary values, and invalid title or metadata ranges.
6. The runner strips U+0000–U+001F, U+007F, and U+0080–U+009F from `title` before publish.
7. The runner truncates `title` to the longest UTF-8 prefix of at most `MAX_TITLE_BYTES` without splitting a scalar.
8. Scrollback content, raw PTY output, and emulator internals are never synchronized state.

## Scrollback

1. Scrollback content lives in a bounded runner-private ring of immutable rows.
2. Rows entering the main-screen scrollback receive consecutive increasing sequence numbers starting from `next_seq`.
3. The ring range is the contiguous half-open interval `[oldest_seq, next_seq)`, starting empty at `epoch = 0` and `oldest_seq = next_seq = 0`.
4. Appending a row assigns `next_seq` to the row and increments `next_seq` by one.
5. Overflow drops oldest rows and advances `oldest_seq` so the newest `MAX_SCROLLBACK_ROWS` rows stay contiguous.
6. Alternate-screen rows never enter main-screen scrollback.
7. `ESC[3J` outside the alternate screen clears the ring and increments `epoch`.
8. `scrollback_before` returns up to `MAX_SCROLLBACK_PAGE` rows below `before_seq` in ascending sequence order with `has_more`.
9. The first page request uses `before_seq = next_seq`, and older pages use the oldest returned sequence.
10. A stale `epoch` fails with `bad_epoch`, and the viewer discards the page and rereads metadata.
11. Scrollback rows use the canonical row encoding of [01-terminal-gridscreen-encoding.md](01-terminal-gridscreen-encoding.md).
12. Request, page, and result wire schemas live in [01-terminal-shell-rpc.md](01-terminal-shell-rpc.md), and one page fits `MAX_FRAME_LEN`.

| Constant | Meaning | Value |
|---|---|---|
| `MAX_SCROLLBACK_ROWS` | rows retained in the private ring | 10,000 |
| `MAX_SCROLLBACK_PAGE` | rows returned by one scrollback call | 64 |
| `MAX_TITLE_BYTES` | largest synced terminal title | 1,024 |

## Actions
Input intents are semantic, and the runner encodes them into PTY bytes using current emulator modes per [01-terminal-emulation.md](01-terminal-emulation.md).

| Action | Request | Result | Behavior |
|---|---|---|---|
| `key` | `TermKeyRequest` | `IntentResult` | Encodes normal/application cursor and keypad modes correctly |
| `paste` | `TermPasteRequest` | `IntentResult` | Sanitizes text and wraps in bracketed-paste markers when that mode is active |
| `mouse` | `TermMouseRequest` | `IntentResult` | Encodes using the active mouse mode and encoding |
| `resize` | `TermResizeRequest` | `IntentResult` | Resizes emulator and PTY, and the next changed screen patch is `replace` |
| `scrollback_before` | `ScrollbackBeforeRequest` | `ScrollbackPage` query result | One older scrollback page |
| `clipboard_text` | `ClipboardTextRequest` | `ClipboardTextResult` query result | Text of the latest accepted clipboard write |

1. Echo and other output return as screen patches, and the viewer never predicts them.
2. The viewer routes pointer input, scrolls, selects, and copies per [01-terminal-viewport.md](01-terminal-viewport.md).
3. The runner ignores a `mouse` action while `mouse_mode` is `none`.
4. `key`, `paste`, `mouse`, and `resize` are WH-17 intents returning `IntentResult`; effective resize size is observable in committed `screen.size`.
5. Actions after shell exit fail with `no_shell` and change no state.
6. A resize of zero or above the grid bound fails with `bad_size` and changes nothing.
7. An unknown or malformed action payload returns `bad_request` with no state change.

## Finish and recovery

1. Shell exit from `exit`, `Ctrl-D`, crash, or signal ends the instance through the platform finish path of PR-33.
2. The runner never auto-respawns a shell, and the pane placement closes when the instance finishes or its last placement closes.
3. A worker reboot starts a fresh shell with the same `iid`, and unrecoverable process-daemon death marks the instance `failed`.
4. A `latticed` restart keeps the shell process alive, and the runner rebuilds private emulator state by replaying retained journal output.
5. A deck reconnect resumes `GridScreen` through sync snapshot or bounded journal replay.
6. R9 declares no emulator checkpoint and reconstructs only from the complete output journal of the current process-session epoch.
7. The terminal keeps no separate output tail; retained output starts at the epoch's first record, and any earlier trim or gap makes exact recovery impossible.
8. When exact reconstruction is impossible, valid trimmed or Gap replay enters `running` then `degraded`, while traps, invalid state, or process mismatch yield `failed` per PR-56 and PR-67, never fabricating screen contents.
9. R9 `latticed-proc` is Linux-first with an in-memory journal, and D60 shared-memory or execve upgrade is deferred.

## Settings

1. One key: `dev.lattice.terminal.font_size`, int, 8–32, default 13, per [../app_sdk/07-settings.md](../app_sdk/07-settings.md).
2. No override writer exists yet, so the viewer supplies schema default 13 as the `font_size` property of its view widget of [../app_sdk/01-view-tree-terminal-view.md](../app_sdk/01-view-tree-terminal-view.md).

## Open questions
- None in version 1.
