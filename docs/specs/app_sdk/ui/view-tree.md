# View tree

Status: draft
Owns: the viewer-facing rendering contract: tree shape, widgets, keys, text styling, reconciliation, and pure rendering rules.

## Design

A viewer renders committed state and environment values into a declarative view tree.

```text
state + env ── render() ─▶ ViewTree ─▶ deck interpreter ─▶ native views
```

1. Viewers compose widgets; they never draw pixels.
2. A tree is flat data with stable keys and parent references.
3. Parent nodes appear before children.
4. Child order is tree order.
5. Rendering is pure: no process, network, file, or device effect occurs inside `render`.
6. The interpreter preserves focus and drafts when tree shape remains stable.
7. The widget vocabulary is versioned and grows by appending variants.
8. Invalid trees never crash the deck. Unsupported-tree presentation is unresolved.

## Details

### Tree shape

```text
root
├─ header: Text
├─ body: Column
│  ├─ line[0]: Lines
│  └─ line[1]: Lines
└─ footer: Row
   ├─ close: Button
   └─ input: Input
```

| Field | Meaning |
|---|---|
| `key` | Viewer-chosen stable identity, unique in the tree |
| `parent` | Key of the containing node |
| `widget` | Widget kind and properties |

1. Keys are unique within one tree.
2. A parent must appear before its children.
3. Children draw in list order.
4. Events name nodes by key.
5. Reusing a key for a different widget kind replaces that subtree.
6. TBD: What key encoding and maximum length does the ABI use?

### Reconciliation

| Changed input | Host behavior |
|---|---|
| Same keys, parents, kinds, container props | Update properties in place |
| Key added | Create element |
| Key removed | Destroy element |
| Parent changed | Move or recreate element |
| Widget kind changed | Recreate element |
| Container props changed | Recreate affected container |

1. In-place updates preserve focus, selection, scroll, and text drafts where meaningful.
2. Viewers should keep keys stable across small state changes.
3. Viewers must not use list indexes as keys for reorderable user content.
4. TBD: Which container properties force recreation for each layout widget?

### Widget vocabulary v0

| Widget | Purpose | Key properties |
|---|---|---|
| `Column` | Vertical layout | gap token step, grow behavior |
| `Row` | Horizontal layout | gap token step, grow behavior |
| `Text` | Styled single text block | text, tone |
| `Lines` | Monospace styled rows | runs, cursor |
| `Terminal` | Keyboard-taking terminal grid | rows, cursor |
| `Button` | Press action | TBD: Which properties are required? |
| `Input` | One-line input that submits and clears | TBD: Which properties are required? |

TBD: What are the exact property names and required fields for each v0 widget?

### Text runs and tones

1. A run has text, a tone, optional background tone, and style flags.
2. Style flags are bold, dim, italic, and underline.
3. Tones are design-token roles.
4. `Rgb` is allowed for data-derived terminal colors.
5. `Rgb` is not a license to hard-code product colors.
6. Apps never hard-code a color that exists in design tokens.

### Monospace cell rules

| Glyph class | Cells |
|---|---:|
| Private Use Area prompt glyph from bundled font | 1 |
| Wide glyph, including CJK and emoji | 2 |
| Other non-ASCII glyph | 1 |
| Combining mark | Stays with base glyph |

1. Rows keep a monospace grid.
2. These rules match terminal-grid rendering, not general proportional text.
3. TBD: Which exact Unicode width tables and emoji sequences apply?

### Viewer purity

| Allowed in render | Forbidden in render |
|---|---|
| Reading committed state | Process effects |
| Reading environment values | Capability calls |
| Constructing view data | Network or file access |
| Formatting text | Device effects |

1. Effects belong in input handlers or runner reducers.
2. Rendering must be deterministic for the same state and environment.
3. Wall-clock formatting inside render is unresolved because pure WASM has no clock import.
4. TBD: Does the host pass current time into render or environment?

### Viewer memory

1. A viewer may hold transient UI memory outside the view tree.
2. That memory is local to the live viewer instance.
3. It never synchronizes and never becomes shared truth.
4. It does not survive deck restart or viewer reload.
5. TBD: What viewer UI state API exists beyond the viewer's own memory?

### Versioning

1. Widget enums append new variants only.
2. Existing variant indexes never change.
3. New input events append in the same way.
4. TBD: What does a deck show when it lacks a widget required by a viewer?
5. TBD: How does the viewer negotiate widget vocabulary version?

### Planned vocabulary

Planned additions include list, table, markdown, diff, toggle, chart, image, media, and browser host views.
They are not part of the stable v0 contract unless documented in this file or [host-views.md](host-views.md).

### Invariants

1. A malformed tree cannot crash the deck.
2. A viewer cannot produce pixels or native handles.
3. Rendering produces no effects.
4. Stable keys preserve local element state across data updates.
5. Product colors come from token roles except explicit data-derived `Rgb`.

### Open questions

- TBD: What is the exact serialized `ViewTree` schema?
- TBD: Does the root have a reserved key or a null parent?
- TBD: How large may one tree be before the host refuses it?
- TBD: How are accessibility labels and roles expressed?
- TBD: How does a viewer request focus, selection, or scroll restoration?
- TBD: Are layout constraints represented in widget properties or a separate layout type?
