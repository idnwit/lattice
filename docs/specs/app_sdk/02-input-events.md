# Input events

Status: draft
Owns: the viewer-facing input-event contract: event kinds, delivery, keyboard and resize semantics, and allowed viewer responses.

Abstract: user input enters a viewer as typed events keyed to a view node. The viewer answers with rpc intent toward the worker or with deck-local host calls. Shared state returns only through sync; viewers never mutate it optimistically.

```mermaid
flowchart LR
    input["native input"] --> event["typed event"] --> viewer["viewer"]
    viewer -- "rpc intent" --> runner["worker runner (../core/03-rpc.md)"]
    viewer -- "deck-local host call" --> hostcall["deck-local capabilities (effects, ports)"]
```

- IE-1: Events reference the target view node by key per [01-view-tree.md](01-view-tree.md).
- IE-2: Viewers never receive raw platform event objects.
- IE-3: Viewer intent for shared state travels as rpc calls per [../core/03-rpc.md](../core/03-rpc.md).
- IE-4: Viewers never optimistically mutate shared state; confirmed state arrives per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- IE-5: Device-local effects never round-trip through the worker merely to return to the same deck.
- IE-6: v1 serves built-in trusted apps only, so no permission machinery exists.

## Event vocabulary v0

| Event | Produced by | Payload |
|---|---|---|
| `Press` | Button or pressable host view | Node key |
| `Submit` | One-line input | Submitted text |
| `Key` | Terminal or keyboard-taking view | Key name and modifiers |
| `Resize` | Terminal or sized host surface | Columns and rows |

- IE-7: Event enums append new variants only.
- IE-8: The host never sends variants outside the negotiated vocabulary version.
- IE-28: An undecodable event is dropped and reported per input-loss rules, never fatal to the viewer.
- IE-30: Event payloads are bounded byte sequences whose maximum length follows [15-wasm-runtime.md](15-wasm-runtime.md).

## Press and submit

- IE-9: `Press` means activation, and pointer, touch, keyboard, and accessibility activation may all produce it.
- IE-10: `Submit(text)` carries the text the user explicitly submitted, and the `Input` widget clears after submit.
- IE-11: TBD: are focus, blur, text-change, selection, and context-menu events part of v1?

## Terminal keys

- IE-12: Key identity is a portable key name plus independent modifier flags, never a platform bitfield.
- IE-29: A key event carries one bounded-length key name and the boolean modifier flags `shift`, `ctrl`, `alt`, and `meta`.
- IE-13: Terminal viewers turn key events into rpc intent, and the runner normally turns that intent into process writes.
- IE-14: The viewer never echoes input locally; echo appears only after process output becomes committed state.
- IE-15: Product chords are captured before app input when the product shell owns them.
- IE-16: TBD: how are text input, IME composition, dead keys, and key repeat represented?

## Resize flow

```mermaid
flowchart LR
    change["layout/window change"] --> measure["host measures cell box"] --> resize["Resize{cols, rows}"] --> intent["viewer sends resize intent when changed"]
```

- IE-17: A resize event occurs on first layout, split changes, and window resize.
- IE-18: The viewer compares the event with committed state before sending resize intent, avoiding redundant loops.
- IE-19: TBD: who owns exact cell measurement and fractional-cell rounding?

## Offline behavior

- IE-20: A deck whose worker link is unusable per [../core/01-connectivity.md](../core/01-connectivity.md) refuses shared-state edits.
- IE-21: The platform does not silently queue shared intent across link loss, and a missing outcome is never retried automatically.
- IE-22: Device-local host calls may still run while the worker link is offline.

## Event ordering

- IE-23: Events from one focused view preserve user-input order.
- IE-24: Ordering across decks follows worker arbitration; ordering across independent device effects is deck-local.
- IE-25: TBD: how are simultaneous input and resize intent ordered for one instance, and does the host coalesce resize events?

## Input-loss reporting

- IE-26: When input cannot be delivered, the error detail identifies the rejected input class well enough for product UI to name it.
- IE-27: Presentation of input loss belongs to product UI, not to this spec.

## Open questions

- TBD: what is the full key-name enumeration, and which keys are guaranteed deliverable on macOS and iOS?
- TBD: how are mouse, drag, hover, scroll, paste, and touch gestures exposed?
- TBD: what mechanism carries deck-local host calls, and which viewer rpc calls are ticketed versus fire and forget?
- TBD: what event rate limits protect a viewer or runner?
