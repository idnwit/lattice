# Terminal emulation

Status: draft
Owns: terminal query replies, the kitty keyboard protocol subset, and key encoding under that protocol for the terminal app.

Abstract: this child of [01-terminal-shell.md](01-terminal-shell.md) fixes how the runner emulator answers programs that probe the terminal, so shells, full-screen programs, and coding agents enable the features Lattice has. Replies and key encoding are runner-private and never enter synchronized state. The keyboard protocol follows the public kitty keyboard protocol; the rules below fix the supported subset.

```mermaid
sequenceDiagram
    participant P as program
    participant E as runner emulator
    P->>E: CSI ? u, then CSI c
    E->>P: CSI ? 0 u, then CSI ? 6 c
    P->>E: CSI > 5 u
    Note over E: stores flag 1 only
    P->>E: Shift+Enter arrives from the deck
    E->>P: CSI 13 ; 2 u
```

## Query replies

| Query | Reply |
|---|---|
| `CSI ? Ps $ p` | `CSI ? Ps ; v $ y`, with `v` of TE-2 |
| `CSI Ps $ p` | `CSI Ps ; 0 $ y` |
| `CSI > q`, `CSI > 0 q` | `DCS > \| lattice ST` |
| `CSI > c`, `CSI > 0 c` | `CSI > 0 ; 0 ; 0 c` |
| `CSI 18 t` | `CSI 8 ; rows ; cols t` |
| `OSC 10 ; ?`, `OSC 11 ; ?`, `OSC 12 ; ?` | the same OSC number with `rgb:rrrr/gggg/bbbb` of TE-4 |
| `CSI ? u` | `CSI ? flags u`, with the active flags of TE-8 |

- TE-1: Replies are written to the PTY in query order, together with the existing `CSI c`, `CSI 5 n`, and `CSI 6 n` replies.
- TE-2: The mode value `v` is `1` when the mode is set, `2` when it is reset, and `0` when the emulator does not implement it.
- TE-3: A mode the emulator only parses and ignores counts as not implemented.
- TE-4: The colors for OSC 10, 11, and 12 are the `fg/term`, `bg/0`, and `accent` tokens, each 8-bit channel repeated to 16 bits.
- TE-5: An OSC color reply ends with the terminator of its query, `BEL` or `ST`.
- TE-6: An OSC 10, 11, or 12 request that sets a color is ignored.
- TE-7: A query replayed from the process journal produces no PTY write.
- TE-25: The replies to one output chunk total at most `MAX_REPLY_BYTES`, and a reply that does not fit whole is dropped.
- TE-28: A reply the process input queue refuses under PR-45 of [../app_sdk/03-process.md](../app_sdk/03-process.md) is dropped without failing the output event.

## Keyboard protocol flags

| Flag | Meaning | Supported |
|---|---|---|
| `1` | Disambiguate escape codes | yes |
| `2` | Report event types | no: the deck sends no release events |
| `4` | Report alternate keys | no |
| `8` | Report all keys as escape codes | no: the deck sends neither the produced text nor the lock state |
| `16` | Report associated text | no |

- TE-8: The emulator stores only supported flags, so `CSI ? u` never reports an unsupported flag.
- TE-9: `CSI = flags ; mode u` replaces the active flags for mode `1` or absent, adds them for mode `2`, and removes them for mode `3`.
- TE-10: `CSI > flags u` saves the active flags on a stack and makes `flags` active, with absent `flags` meaning `0`.
- TE-11: `CSI < n u` restores `n` saved entries, with absent or zero `n` meaning `1`, and restoring past the first entry makes the active flags `0`.
- TE-12: The main and alternate screens keep separate active flags and stacks.
- TE-13: A stack holds at most `MAX_KEYBOARD_STACK` entries, and a push onto a full stack drops its oldest entry.
- TE-14: A full reset (`ESC c`) clears the flags and stacks of both screens.
- TE-26: Each `CSI ? 1049 h` clears the alternate screen's flags and stack, so a crashed program leaves none to the next one, while the main screen keeps its own as in kitty.

## Key encoding

- TE-15: With active flags `0`, key encoding is unchanged and `Shift+Enter` sends `CR`.
- TE-16: With flag `1`, `Escape` and every character key with `ctrl`, `alt`, or `meta` encode as `CSI code ; mods u`.
- TE-17: With flag `1`, `Enter`, `Tab`, and `Backspace` keep their legacy bytes without modifiers and encode as `CSI code ; mods u` with codes `13`, `9`, and `127` when a modifier is held.
- TE-18: With flag `1`, a character key with no modifier or only `shift` sends its text.
- TE-20: `code` is the lowercase form of the scalar the deck reports, not kitty's unshifted key, so `Ctrl+Shift+2` reported as `@` without `shift` encodes as `CSI 64 ; 5 u`, and `mods` is `1 + shift(1) + alt(2) + ctrl(4) + meta(8)`.
- TE-21: The `; mods` part is omitted when no modifier is held.
- TE-22: Cursor, editing, and function keys keep their legacy forms under every flag except as TE-27 states, so `F1` to `F4` without modifiers send their `SS3` forms, while cursor keys use `SS3` only in cursor key mode without modifiers.
- TE-23: Paste, mouse, and bracketed-paste encoding do not depend on keyboard flags.
- TE-24: In the legacy encoding `ctrl` sends `0x00` for `2`, `0x1B` to `0x1F` for `3` to `7`, `0x7F` for `8`, `0x1F` for `/`, and the plain digit for `0`, `1`, and `9`.
- TE-27: With flag `1`, `F3` with a modifier encodes as `CSI 13 ; mods ~`, because `CSI 1 ; mods R` reads as a cursor position report.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_KEYBOARD_STACK` | saved keyboard flag entries per screen | 16 |
| `MAX_REPLY_BYTES` | reply bytes owed for one output chunk | 16384 |

## Open questions

- TBD: how does a focus change on one of several decks map to focus reporting (`DECSET 1004`)?
- TBD: does the deck need key release events for flag `2`?
