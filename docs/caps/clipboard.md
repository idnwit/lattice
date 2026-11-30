# Capability: clipboard

Status: draft
Owns: the deck clipboard, as seen by apps. Replaces the permissions `clipboard_read` and `clipboard_write`.
Id: `dev.lattice.deck.clipboard`, version 1. Sides: viewer (deck only). Decision: D63.

## Methods

| Method | Effect on this deck |
|---|---|
| `write_text(text)` | Put `text` on this deck's clipboard |

## Needs

TBD: reading the clipboard. Calls return no data, and a level-triggered need would expose every copy. A one-shot read event?

## Permission

```toml
[caps."dev.lattice.deck.clipboard"]
version = 1
write = true    # proposed field
read = false    # proposed field
```

## Invariants

1. Clipboard content never goes to the worker. Check: test `clipboard_text_stays_on_the_deck`.
2. Without `read`, no clipboard content reaches the viewer. Check: test `no_clipboard_read_without_grant`.
