# Input events

Status: draft
Owns: the viewer-facing input-event contract: event kinds, delivery, keyboard and resize semantics, and allowed viewer responses.

## Design

User input enters a viewer as typed events. The viewer responds with app actions or capability calls.

```text
native input ─▶ UiEvent ─▶ viewer handle()
                              ├─ cx.app()       shared app intent
                              └─ cx.call::<C>() capability effect
```

1. Events reference the target view node by key.
2. Viewers never receive raw platform event objects.
3. `cx.app()` sends shared intent to the runner.
4. `cx.call::<C>()` invokes a capability without entering app reducers.
5. Capability calls are fire and forget; app action outcome semantics are separate.
6. Viewers never optimistically mutate shared state.
7. Confirmed state returns through instance state or environment updates.
8. Device-local intent must not go through the worker merely to return to the same deck.

## Details

### Event vocabulary v0

| Event | Produced by | Payload |
|---|---|---|
| `Press` | Button or pressable host view | Node key |
| `Submit` | One-line input | Submitted text |
| `Key` | Terminal or keyboard-taking view | Key name and modifiers |
| `Resize` | Terminal or sized host surface | Columns and rows |

1. Event enums append new variants only.
2. TBD: Can old viewers ignore unknown events without failing decode?
3. TBD: What exact serialized representation carries the target node key?

### Press and submit

1. `Press` means activation, not mouse-down.
2. Pointer, touch, keyboard, and accessibility activation may all produce `Press`.
3. `Submit(text)` sends the text the user explicitly submitted.
4. The v0 `Input` widget clears after submit.
5. TBD: Are focus, blur, text-change, selection, and context-menu events part of v1?

### Terminal keys

| Input aspect | Contract |
|---|---|
| Key identity | Portable key name plus modifiers |
| Text input | TBD: How is text encoded for terminal semantics? |
| Modifier state | Independent flags, not a platform bitfield exposed to apps |
| Repeat | TBD: Does the host generate repeat events? |
| Composition | TBD: How are IME and dead-key sequences represented? |

1. Terminal viewers convert key events into app actions.
2. The terminal runner normally turns input actions into process writes.
3. The viewer does not locally echo input.
4. Echo appears only after process output becomes committed state.
5. Product chords are captured before app input when the product shell owns them.
6. TBD: Which keys are guaranteed deliverable to apps on macOS and iOS?

### Resize flow

```text
layout/window change
      │
      ▼
interpreter measures cell box
      │
      ▼
UiEvent::Resize{cols, rows}
      │
      ▼
viewer sends app resize action when changed
```

1. The interpreter measures the terminal's available box.
2. A resize event occurs on first layout, split changes, and window resize.
3. The viewer compares the event with committed state before sending resize.
4. This avoids redundant resize loops.
5. TBD: Who owns exact cell measurement and fractional-cell rounding?

### Viewer response types

| Response | Destination | Use |
|---|---|---|
| `cx.app().<action>()` | Runner reducer | Shared instance intent |
| `cx.call::<C>()` | Capability host | Platform or device effect |
| none | — | Ignore event |

1. App action results may resolve through typed tickets where the SDK exposes them.
2. Capability calls are fire and forget.
3. Shared state changes render only after worker confirmation.
4. Device-local effects render through deck environment state when observable.
5. TBD: Which viewer actions are ticketed and which remain fire and forget?

### Offline behavior

1. A deck with no usable worker link refuses shared-state edits.
2. The local refusal code is `deck.offline`.
3. The platform does not silently queue shared actions across link loss.
4. A missing action outcome is unknown and is not retried automatically.
5. Device-only capability calls may still run while a worker link is offline.
6. TBD: Which capability calls are safe to accept during a stalled link?

### Event ordering

1. Events from one focused view preserve user-input order.
2. Ordering across multiple decks follows worker arbitration for shared actions.
3. Ordering across independent device effects is deck-local.
4. TBD: How are simultaneous input and resize actions ordered for one instance?
5. TBD: Does the host coalesce resize events?

### Input-loss reporting

1. When input cannot be delivered, product UI names the input by chord or action.
2. A key uses a label such as `ctrl+c` or `enter`.
3. An empty submit uses `(empty line)`.
4. Exact presentation belongs to product UI specs.
5. The SDK requires enough error detail to identify the rejected input class.

### Invariants

1. Viewers receive typed input events, never native event objects.
2. Viewers never mutate shared state optimistically.
3. Device-local effects do not require worker confirmation.
4. Shared actions are never automatically resent after link loss.
5. Product-owned chords do not leak unexpectedly into app terminal input.

### Open questions

- TBD: What is the full key-name enumeration?
- TBD: How are IME composition, dead keys, paste, and bracketed paste represented?
- TBD: How are mouse, drag, hover, scroll, and touch gestures exposed?
- TBD: Are accessibility activations distinct events or normalized to `Press`?
- TBD: What event rate limits protect a viewer or runner?
- TBD: Can a viewer mark an event handled or request capture of future keys?
