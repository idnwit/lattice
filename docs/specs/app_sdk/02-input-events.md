# Input events

Status: draft
Owns: the viewer-facing input-event contract: event kinds, delivery, keyboard and resize semantics, and allowed viewer responses.

Abstract: user input enters a viewer as typed events keyed to a view node. The viewer answers with rpc intent toward the worker; deck-local host calls are a later ABI/capability path. Shared state returns only through sync; viewers never mutate it optimistically. Vocabulary v0 remains byte-for-byte fixed, and v1 additions live in [02-input-events-v1.md](02-input-events-v1.md).

```mermaid
flowchart LR
    input["native input"] --> event["typed event"] --> viewer["viewer"]
    viewer -- "rpc intent" --> runner["worker runner (../core/03-rpc.md)"]
    viewer -- "deck-local host call (later ABI)" --> hostcall["deck-local capabilities (effects, ports)"]
```

- IE-1: Events reference the target view node by key per [01-view-tree.md](01-view-tree.md).
- IE-2: Viewers never receive raw platform event objects.
- IE-3: Viewer intent for shared state travels as rpc calls per [../core/03-rpc.md](../core/03-rpc.md).
- IE-4: Viewers never optimistically mutate shared state; confirmed state arrives per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- IE-5: Device-local effects never round-trip through the worker merely to return to the same deck.
- IE-6: Every host capability invoked by a viewer requires explicit manifest permission declarations.

## Event vocabulary

| Event | Produced by | Payload |
|---|---|---|
| `Press` | Button or pressable host view | Unit |
| `Submit` | One-line input | Submitted text |
| `Key` | Terminal or keyboard-taking view | Key name and modifiers |
| `Resize` | Terminal or sized host surface | Columns and rows |
| `Paste` | v1 focused text-taking view | Inserted text |
| `Mouse` | v1 focused terminal | Button, action, cell coordinates, modifiers |

- IE-7: Event enums append new variants only, and existing variant indices never change or recycle.
- IE-8: Input has no independent version negotiation; the host sends the vocabulary matching the last accepted tree version per [02-input-events-v1.md](02-input-events-v1.md).
- IE-28: A malformed event, including an undecodable or validation-failing event, is dropped and reported per input-loss rules, never fatal to the viewer.
- IE-30: Event payloads are bounded byte sequences whose maximum length is `IE_MAX_EVENT_BYTES`.

| Constant | Meaning | Value |
|---|---|---|
| `IE_MAX_EVENT_BYTES` | largest serialized input event | 65,536 |

## Serialized schema v0

- IE-31: Events encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- IE-32: One input event is the record `{ key: string, event: InputEvent }` — normative byte-for-byte — where `key` is the target view-node key.
- IE-33: In vocabulary v0, enum `InputEvent` encodes with exactly these variants in this order — `0 = press`, `1 = submit { text: string }`, `2 = key { name: KeyName, shift: bool, ctrl: bool, alt: bool, meta: bool }`, `3 = resize { cols: u32, rows: u32 }` — normative byte-for-byte.
- IE-34: Vocabulary v1 appends tags `4 = paste` and `5 = mouse` per [02-input-events-v1.md](02-input-events-v1.md), leaving v0 bytes and fixtures unchanged.
- IE-41: The target key satisfies the view-tree key shape: non-empty and at most `MAX_NODE_KEY_BYTES` of [01-view-tree-encoding.md](01-view-tree-encoding.md).

## Key names v0

Enum `KeyName` encodes with exactly these variants in this order, normative byte-for-byte and append-only per [../core/04-sync-state.md](../core/04-sync-state.md):

| Variant | Key |
|---|---|
| 0 = `enter` | Enter or Return |
| 1 = `escape` | Escape |
| 2 = `tab` | Tab |
| 3 = `backspace` | Backspace |
| 4 = `delete` | Forward delete |
| 5 = `arrow_up` | Arrow up |
| 6 = `arrow_down` | Arrow down |
| 7 = `arrow_left` | Arrow left |
| 8 = `arrow_right` | Arrow right |
| 9 = `home` | Home |
| 10 = `end` | End |
| 11 = `page_up` | Page up |
| 12 = `page_down` | Page down |
| 13 = `character(string)` | Printable key |

- IE-35: The `character` variant covers printable keys, and the named variants cover non-printable keys.
- IE-36: This enumeration names key identities only; it assigns no meaning, chord, or action to any key.
- IE-38: A `character` payload is valid only when its string is exactly one Unicode scalar value.
- IE-39: A `resize` payload is valid only when `cols` and `rows` are both nonzero.
- IE-40: The host never produces `press` or `submit` for a widget whose `enabled` property is false.
- IE-42: Vocabulary v1 appends key names `14 = f1` through `25 = f12` per [02-input-events-v1.md](02-input-events-v1.md).

## Press, submit, and terminal keys

- IE-9: `Press` means activation, and pointer, touch, keyboard, and accessibility activation may all produce it.
- IE-10: `Submit(text)` carries the text the user explicitly submitted, and the `Input` widget clears after submit.
- IE-11: Focus, blur, text-change, selection, and context-menu events have no representation in vocabulary v0 or v1.
- IE-12: Key identity is a portable key name plus independent modifier flags, never a platform bitfield.
- IE-13: Terminal viewers turn key events into rpc intent, and the runner normally turns that intent into process writes.
- IE-14: The viewer never echoes input locally; echo appears only after process output becomes committed state.
- IE-15: Product chords are captured before app input when the product shell owns them.
- IE-16: IME composition, dead keys, and key-release events have no representation in vocabulary v1.
- IE-37: Pointer drag, hover, scroll, touch gestures, paste, and mouse have no v0 representation, and `press` is the only v0 pointer-derived event.
- IE-29: A key event carries one `KeyName` and the boolean modifier flags `shift`, `ctrl`, `alt`, and `meta`.

## Resize flow

- IE-17: A resize event occurs on first layout, split changes, and window resize, and the host measures the cell box.
- IE-18: The viewer compares the event with committed state before sending resize intent, avoiding redundant loops.
- IE-19: The deck host owns exact cell measurement and fractional-cell rounding; the viewer never measures cells.
- IE-43: The host coalesces pending resize events per node to the latest cells and orders them before later input per [02-input-events-v1.md](02-input-events-v1.md).
- IE-25: Resize delivery applies to sized v1 terminal views; the v0 demo has no sized host surface.

## Offline behavior

- IE-20: A deck whose worker link is unusable per [../core/01-connectivity.md](../core/01-connectivity.md) refuses shared-state edits.
- IE-21: The platform does not silently queue shared intent across link loss, and a missing outcome is never retried automatically.
- IE-22: Device-local host calls may still run while the worker link is offline.

## Event ordering

- IE-23: Events from one focused view preserve user-input order.
- IE-24: Ordering across decks follows worker arbitration; ordering across independent device effects is deck-local.

## Input-loss reporting

- IE-26: When input cannot be delivered, the error detail identifies the rejected input class well enough for product UI to name it.
- IE-27: Presentation of input loss belongs to product UI, not to this spec.
- IE-44: The host refuses excess input over the rate or queue bounds of [02-input-events-v1.md](02-input-events-v1.md) and reports it through IE-26, and the deck never retries it.

## Open questions

- TBD: which keys of the `KeyName` enumeration are guaranteed deliverable on macOS and iOS?
- TBD: what mechanism carries deck-local host calls, and which viewer rpc calls are ticketed versus fire and forget?
