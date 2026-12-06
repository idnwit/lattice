# Clipboard

Status: draft
Owns: the viewer-facing clipboard contract on the viewing deck.

Abstract: a viewer writes text to the local clipboard of the deck it runs on. Clipboard contents never travel to the worker as platform behavior. Reading is unresolved because continuous access would expose every copy.

```mermaid
flowchart LR
    viewer["viewer"] -- "write_text(text)" --> clip["this deck's clipboard"]
```

- CB-1: Effects are local to the deck where the viewer runs.
- CB-2: Clipboard contents never go to the worker as a platform requirement.
- CB-3: v1 serves built-in trusted apps only, so no permission machinery exists.
- CB-4: Apps must not use shared worker state as a clipboard side channel.
- CB-5: TBD: what mechanism carries the write call from viewer WASM to the deck host?

## Methods

| Method | Effect |
|---|---|
| `write_text(text)` | Replace the current clipboard contents on this deck |

- CB-6: The method is fire and forget.
- CB-7: TBD: does success produce a transient confirmation in host UI?
- CB-8: TBD: what maximum text length applies?
- CB-9: TBD: are rich text, files, images, or multiple representations supported?

## Reading

- CB-10: No read method exists in v1.
- CB-11: Continuous read access would expose every copied item, so a one-shot explicit read is the leading candidate.
- CB-12: TBD: what exact user interaction authorizes a clipboard read?

## Privacy boundary

| Data flow | Allowed |
|---|---|
| Viewer-provided text → this deck clipboard | Yes |
| Clipboard text → viewer | Only under the unresolved read contract |
| Clipboard text → worker | Never as platform behavior |
| Clipboard text → synchronized app state | Never without explicit user action |

- CB-13: An explicit paste action by the user differs from background clipboard reading.
- CB-14: TBD: does paste into an input count as clipboard read authorization?

## Platform behavior

- CB-15: Desktop decks use the system clipboard; mobile decks use the platform pasteboard.
- CB-16: Platform privacy notices may appear outside Lattice control.
- CB-17: TBD: are clipboard writes allowed while the deck is backgrounded on iOS?

## Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Copy a command after explicit activation | Monitoring clipboard contents |
| Copy a generated non-secret reference | Copying generated instance secrets |
| Copy user-visible error text | Silent credential transfer |

## Invariants

- CB-18: Clipboard write affects only the viewing deck.
- CB-19: Clipboard content never reaches the worker as a platform clipboard effect.
- CB-20: Apps cannot use this contract to bypass worker confirmation for shared state per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).

## Open questions

- TBD: what is the clipboard read interaction and event shape?
- TBD: should writes require a recent user gesture?
- TBD: what are text size and rate limits?
- TBD: how are clipboard types beyond plain text represented?
