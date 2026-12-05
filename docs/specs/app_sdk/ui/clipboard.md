# Clipboard

Status: draft
Owns: the viewer-facing clipboard capability on the viewing deck.
Capability id: `dev.lattice.deck.clipboard`, version 1. Side: viewer.

## Design

Clipboard capability writes text to the local clipboard of the viewing device.

```text
viewer ── write_text(text) ─▶ this deck clipboard
```

1. Effects are local to the deck where the viewer runs.
2. Clipboard contents never go to the worker as a platform requirement.
3. Write access and read access are separate permissions.
4. Clipboard reading is unresolved because continuous needs would expose every copy.
5. Apps must not use shared worker state as a clipboard side channel.

## Details

### Permission

```toml
[caps."dev.lattice.deck.clipboard"]
version = 1
write = true
read = false
```

| Field | Meaning |
|---|---|
| `write` | May place text on this deck clipboard |
| `read` | May receive clipboard text from this deck |

1. Field names are proposed.
2. Install review must distinguish read from write.
3. TBD: Is `read = false` omitted when unsupported or explicitly stored?

### Methods

| Method | Effect |
|---|---|
| `write_text(text)` | Put text on this deck clipboard |

1. The method replaces the current clipboard contents.
2. It is fire and forget.
3. TBD: Does success produce a transient confirmation in host UI?
4. TBD: What maximum text length applies?
5. TBD: Are rich text, files, images, or multiple clipboard representations supported?

### Reading

No read method or need is stable.

1. Calls return no data by design.
2. A level-triggered clipboard need would expose every copied item.
3. A one-shot explicit read event is the leading candidate.
4. Read access may require a user gesture or system consent.
5. TBD: What exact user interaction authorizes clipboard read?

### Privacy boundary

| Data flow | Allowed |
|---|---|
| Viewer-provided text → this deck clipboard | With write grant |
| Clipboard text → viewer | Only under unresolved read contract |
| Clipboard text → worker | Never as platform behavior |
| Clipboard text → synchronized app state | Apps must not do this without explicit user action |

1. An explicit paste action by the user is different from background clipboard reading.
2. TBD: Does paste into an input count as clipboard read permission?
3. TBD: How are sensitive clipboard values presented in permission review?

### Platform behavior

1. On desktop, the system clipboard is used.
2. On mobile, the platform pasteboard is used.
3. Platform privacy notices may appear outside Lattice control.
4. TBD: Are clipboard writes allowed while the deck is backgrounded on iOS?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Copy a command after explicit activation | Monitoring clipboard contents |
| Copy a generated non-secret reference | Copying generated instance secrets |
| Copy user-visible error text | Silent credential transfer |

### Invariants

1. Clipboard content never goes to the worker as a platform clipboard effect.
2. Without read permission, clipboard content never reaches the viewer.
3. Clipboard write affects only the viewing deck.
4. Apps cannot use this capability to bypass worker confirmation for shared state.

### Open questions

- TBD: What is the clipboard read interaction and event shape?
- TBD: Should writes require a recent user gesture?
- TBD: What are text size and rate limits?
- TBD: How are clipboard types beyond plain text represented?
- TBD: Does the host offer copy confirmation or rely on product UI?
