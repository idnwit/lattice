# Input events v1

Status: draft
Owns: appended input-event v1 schemas, key name additions, version binding to view trees, terminal cell measurement and resize delivery, and host delivery bounds and loss labels.

Abstract: this child of [02-input-events.md](02-input-events.md) appends `Paste`, `Mouse`, and F-key names needed by terminal views. Input events carry no version field, so the host selects the event vocabulary from the last accepted view-tree version of [01-view-tree-v1.md](01-view-tree-v1.md). Vocabulary v0 events, key names, and frozen fixtures remain byte-for-byte unchanged. Encoding and decode rules follow RPC-35 of [../core/03-rpc.md](../core/03-rpc.md) and IE-31..41 of [02-input-events.md](02-input-events.md).

## Version binding

- IE-45: The input vocabulary follows the `vocabulary_version` of the last accepted tree for that viewer, with no independent event handshake.
- IE-46: For an accepted version-0 tree, the host sends only `InputEvent` tags `0..3` and `KeyName` tags `0..13`.
- IE-47: For an accepted version-1 tree, the host may send `InputEvent` tags `0..6` and `KeyName` tags `0..25`.
- IE-48: With no accepted tree, or after a malformed or incompatible tree, the host sends no input events until a tree is accepted.
- IE-49: A v1 host still accepts v0 trees and frozen v0 packages, and emits only v0 vocabulary to their viewers.

## Serialized schema v1

```text
InputEvent v1 appends:
4 = paste { text: string }
5 = mouse { action: MouseAction, button: MouseButton, col: u32, row: u32,
            shift: bool, ctrl: bool, alt: bool, meta: bool }
6 = multi_press { count: u32, col: u32, row: u32 }
MouseAction = 0 = press | 1 = release | 2 = motion | 3 = wheel
MouseButton = 0 = none | 1 = left | 2 = middle | 3 = right
            | 4 = wheel_up | 5 = wheel_down | 6 = wheel_left | 7 = wheel_right
KeyName v1 appends:
14 = f1 | 15 = f2 | 16 = f3 | 17 = f4 | 18 = f5 | 19 = f6
20 = f7 | 21 = f8 | 22 = f9 | 23 = f10 | 24 = f11 | 25 = f12
```

- IE-50: New variants encode after all v0 variants with the tags and field order shown, and the `{ key, event }` record wrapper is unchanged.
- IE-51: A `paste` event carries UTF-8 text of at most `IE_MAX_PASTE_BYTES`, and the complete encoded event respects `IE_MAX_EVENT_BYTES`.
- IE-52: The deck paste chord reads the deck clipboard and produces one `paste` event for the focused text-taking node, with no clipboard read effect.
- IE-53: A `mouse` event requires a valid action and button pair: press/release take left, middle, or right; wheel takes a wheel button; motion takes none or left, middle, or right.
- IE-54: Mouse coordinates are zero-based cell offsets, and the host delivers `mouse` only to a focused v1 `terminal` or `terminal_view` node, except the `release` of VT-78 in [01-view-tree-terminal-view.md](01-view-tree-terminal-view.md).
- IE-55: The host delivers key-down and key auto-repeat as `key` events, never delivering a release event in v1, and the viewer maps each to terminal key action `press`.
- IE-56: `key` events use v0 shape unchanged, and `KeyName` tags `14..=25` name `f1..=f12` append-only.
- IE-57: `resize` keeps v0 tag `3` and v0 shape, and the host clamps measured cells to `MAX_TERMINAL_COLS` and `MAX_TERMINAL_ROWS` of [01-view-tree-v1.md](01-view-tree-v1.md).
- IE-58: The viewer routes terminal mouse input between the program and local scrolling and selection per [../apps/01-terminal-viewport.md](../apps/01-terminal-viewport.md).
- IE-64: A `multi_press` carries a click count of `2` or `3` and the zero-based cell of a left press.
- IE-65: The host sends the `mouse` press first, then `multi_press` when the click count is `2` or `3`.
- IE-66: The host sends `multi_press` only to a focused `terminal_view` node, so an older viewer never receives tag `6`.

## Cell measurement and resize ordering

1. The deck host owns exact cell measurement and fractional-cell rounding per IE-19, and the viewer never measures cells.
2. The host derives `cell_w` and `cell_h` from the resolved Terminal `font_size` and the bundled monospace font.
3. Measured `cols` is `max(1, floor(available_width / cell_w))`, measured `rows` is `max(1, floor(available_height / cell_h))`, and remainders are discarded.
4. Measured cells clamp to `MAX_TERMINAL_COLS` and `MAX_TERMINAL_ROWS`.
5. The host emits `resize` on first layout, focus gain, placement layout change, and font size change, and suppresses unchanged cell counts.
6. Pending resize events for one node coalesce to the latest measured cells, and the emitted resize precedes later key, paste, or mouse events at that geometry.
7. The viewer compares the resize with committed state before sending resize intent per IE-18.
8. When several hosts or windows show one terminal, the resize sent last wins, and a host never answers a committed size it did not send with its own size.

## Delivery, rate, and loss labels

- IE-59: An event exceeding `IE_MAX_PENDING_EVENTS` pending per viewer or `IE_MAX_EVENTS_PER_SECOND` in a rolling second is refused and reported through IE-26, never retried.
- IE-60: A refused or dropped input carries its class token from `press`, `submit`, `key`, `paste`, `mouse`, `resize`, or `multi_press` in host error detail.
- IE-61: A key label joins modifiers in order `ctrl`, `alt`, `shift`, `meta` with `+`, then a key token, with no spaces.
- IE-62: A named key token is its lowercase `KeyName` variant name, and a character token is its scalar with ASCII letters lowercased.
- IE-63: Labels of `paste`, `mouse`, `resize`, and `multi_press` events are exactly those four names.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `IE_MAX_PASTE_BYTES` | largest `paste` text in UTF-8 bytes | 65,408 |
| `IE_MAX_PENDING_EVENTS` | most pending input events per viewer | 256 |
| `IE_MAX_EVENTS_PER_SECOND` | most delivered input events per viewer in a rolling second | 1,000 |

## Open questions

- None in version 1.
