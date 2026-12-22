# Terminal shell action wire

Status: draft
Owns: exact canonical postcard request, result, and error schemas of terminal shell actions and the scrollback query.

Abstract: this child of [01-terminal-shell.md](01-terminal-shell.md) fixes the semantic action payloads exchanged between the terminal viewer and runner. Intent actions follow the app intent method shape and uniform `IntentResult` of [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md). The scrollback page is a read-only query whose response is not `IntentResult`. Encodings are canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md), and field and enum orders below are normative byte-for-byte.

## Methods and responses

- TR-1: Intent wire methods are `app.dev.lattice.terminal.<iid>.key`, `paste`, `mouse`, and `resize` per PM-7 of [../app_sdk/13-platform-methods.md](../app_sdk/13-platform-methods.md).
- TR-2: Each intent request frame carries exactly the canonical postcard record of the table below, and its response is the uniform `IntentResult` of WH-14 and WH-17.
- TR-3: An intent error carries the exact wire code of its `TermError` variant as the `IntentResult::error` string, with no detail suffix.
- TR-4: Unknown action names and payloads failing canonical postcard decode or schema validation return `bad_request` without state change.
- TR-5: Payloads over `MAX_INTENT_BYTES` reset before dispatch per WH-42, and requests within the bound reach the runner for validation.
- TR-6: The scrollback method `app.dev.lattice.terminal.<iid>.scrollback_before` is a read-only query, not a WH-17 intent, with response `ScrollbackResult`.
- TR-7: All requests and query responses encode as canonical postcard, rejecting trailing bytes, non-minimal varints, and unknown enum tags.

```text
TermKeyRequest        { name: KeyName, action: KeyAction, shift: bool, ctrl: bool, alt: bool, meta: bool }
KeyAction              = 0 = press | 1 = repeat | 2 = release
TermPasteRequest      { text: string }
TermMouseRequest      { action: MouseAction, button: MouseButton, col: u32, row: u32,
                        shift: bool, ctrl: bool, alt: bool, meta: bool }
MouseAction            = 0 = press | 1 = release | 2 = motion | 3 = wheel
MouseButton            = 0 = none | 1 = left | 2 = middle | 3 = right
                       | 4 = wheel_up | 5 = wheel_down | 6 = wheel_left | 7 = wheel_right
TermResizeRequest     { cols: u32, rows: u32 }
ScrollbackBeforeRequest { epoch: u64, before_seq: u64, limit: u32 }
ScrollbackRow         { seq: u64, row: Row, wrap_width: u32 }
ScrollbackPage        { rows: seq<ScrollbackRow>, has_more: bool }
ScrollbackResult      = 0 = ok(ScrollbackPage) | 1 = error(TermError)
ClipboardTextRequest  { seq: u64 }
ClipboardTextResult   = 0 = ok(string) | 1 = error(TermError)
TermError             = 0 = no_shell | 1 = bad_size | 2 = bad_epoch | 3 = bad_request
```

- TR-8: `KeyName` is the append-only key enumeration of [../app_sdk/02-input-events-v1.md](../app_sdk/02-input-events-v1.md), and `Character` holds exactly one Unicode scalar value.
- TR-9: `Row` is the canonical row record `{ runs: seq<Run> }` of [01-terminal-gridscreen-encoding.md](01-terminal-gridscreen-encoding.md), and scrollback rows are canonical rows.

## Key action

1. `press` and `repeat` encode the key using current cursor, keypad, backspace, and application modes of the emulator.
2. `release` is accepted and writes zero PTY bytes.
3. Modifier flags are independent booleans and never replace the key identity.
4. A `Character` payload with other than one Unicode scalar returns `bad_request`.
5. Each input v1 `Key` event maps to action `press`; host auto-repeat arrives as another `Key` event.
6. A key action after shell exit returns `no_shell`.

## Paste action

- TR-10: `TermPasteRequest.text` is at most `IE_MAX_PASTE_BYTES` of [../app_sdk/02-input-events-v1.md](../app_sdk/02-input-events-v1.md), and a larger text returns `bad_request`.
- TR-11: Sanitization normalizes CR and CRLF to LF, keeps tab and LF, and drops all other C0, DEL, and C1 controls.
- TR-12: Dropping ESC removes every escape sequence and every paste-end marker before PTY writing.
- TR-13: When bracketed paste mode is active, nonempty sanitized text is wrapped in `ESC[200~` and `ESC[201~`.
- TR-14: When bracketed paste mode is inactive, the sanitized text is written without markers.
- TR-15: Empty sanitized text writes zero PTY bytes and returns success.
- TR-16: A paste action after shell exit returns `no_shell`.

## Mouse action

| Action | Allowed button values |
|---|---|
| `press`, `release` | `left`, `middle`, `right` |
| `wheel` | `wheel_up`, `wheel_down`, `wheel_left`, `wheel_right` |
| `motion` | `none`, `left`, `middle`, `right` |

1. Any other action and button pair returns `bad_request` without state change.
2. A request while `mouse_mode` is `none` is ignored and succeeds without writing PTY bytes.
3. Coordinates are zero-based cells, and a coordinate at or beyond the grid edge is ignored without PTY bytes.
4. Modifier flags `shift`, `ctrl`, `alt`, and `meta` are independent booleans.
5. The runner encodes the event using the active mouse reporting mode and encoding, and the action after shell exit returns `no_shell`.

## Resize action

1. `cols` and `rows` must satisfy `1 <= cols <= MAX_GRID_COLS` and `1 <= rows <= MAX_GRID_ROWS`, or the action returns `bad_size` with no change.
2. A resize equal to current size returns success without PTY write or state change.
3. A changed resize updates emulator and PTY size, and the next changed screen publication uses `replace` per [01-terminal-gridscreen.md](01-terminal-gridscreen.md).
4. The viewer does not wait for a per-action size response, because confirmed `screen.size` carries the effective size.
5. A resize after shell exit returns `no_shell`.

## Scrollback query

1. The request carries `epoch`, `before_seq`, and `limit`, with `limit` in `1..=MAX_SCROLLBACK_PAGE` or the query returns `bad_request`.
2. A request epoch unequal to `scrollback_meta.epoch` returns `bad_epoch`.
3. Let `before` be `min(before_seq, scrollback_meta.next_seq)`, and select rows with sequences in `[oldest_seq, before)`.
4. The page holds the up to `limit` highest sequences in that interval ascending, and `has_more` is true iff an older row remains.
5. A page of `MAX_SCROLLBACK_PAGE` worst-case rows stays within `MAX_FRAME_LEN` and fits one query response frame.
6. Rows use the canonical row encoding of [01-terminal-gridscreen-encoding.md](01-terminal-gridscreen-encoding.md).

## Clipboard query

- TR-19: `clipboard_text` is a read-only query returning the runner's stored text when `seq` equals `clipboard_seq`.
- TR-20: Any other `seq` returns `bad_request`.

## Query dependency

- TR-17: This spec defines only the app-owned request and response bytes of the scrollback query; it does not redefine `IntentResult` or intent dispatch.
- TR-18: Serving the query uses the additive `lattice:app@1.1.0` query dispatch of [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md) (WH-63 to WH-69) and the manifest `queries = ["scrollback_before", "clipboard_text"]` entry of [../app_sdk/12-package-manifest.md](../app_sdk/12-package-manifest.md).

## Open questions
