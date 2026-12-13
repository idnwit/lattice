# lattice-deck-ui

NSH adapter for the R4 deck renderer.

The crate generates design tokens from `docs/design-system/tokens.json`, interprets vocabulary-v0 view-tree nodes generically (`Column`, `Row`, `Text`, `Button`, and `Input`), and composes the minimal desktop shell frame produced by `lattice-deck-model`: title bar, worker rail, worker panel, workspace, tools panel, and status bar.

It is pure Rust NSH (`nsh-core =0.8.1`, default features disabled). It contains no demo-specific tree branches, networking, WASM execution, mobile layout, or product chords.

## Interface

`deck_shell(frame, on_input)` is the shell entry point. `frame` is a reactive `ShellFrame` from `lattice-deck-model`; `on_input` receives every chrome or viewer input as `ShellInput` for the caller to route back through the model. `view_tree(nodes, on_event)` is the generic vocabulary-v0 interpreter used for main and extension surfaces.

The interpreter keys rows by length-encoded lineage and widget variant. Same-variant property changes update in place, sibling reorder reuses rows, and a key, parent, or variant change recreates the affected descendant lineage. Disabled widgets are both visually inactive and semantically unable to emit events.

## Status

This NSH adapter is temporary; decision D67 replaces it with a GPUI adapter
over the same `lattice-deck-model` frames. It renders failed-pane content
(WS-42) and the failed header label. TBD: the pane focus ring (WS-29,
`focus.pane`), stale-pane dim and `status/wait` border (WS-32, WS-33), and the
link glyph in stale headers (WS-46) are exposed by `PlacementFrame` but drawn
only by the GPUI adapter `lattice-deck-gpui`.
