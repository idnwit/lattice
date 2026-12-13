# 05 — Deck

Status: legacy reference (pre-greenfield) — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: deck core, UI layer, platform targets.

## Summary

A **deck** is the user's control center: the node that shows and steers workers.
It is a Rust core plus a UI drawn by a **GPUI** adapter (`gpui` 0.3, D67) that interprets the Lattice view tree.
The whole project is 100% Rust; D67 supersedes the NSH UI of D7, and NSH statements below are marked historical.

## Targets

| Order | Platform | UI backend | Notes |
|---|---|---|---|
| first | macOS | GPUI | Desktop views. TBD: minimum macOS version under GPUI? |
| first | Linux desktop | GPUI | Desktop views. TBD: which system packages and display server? |
| next | iOS / iPadOS | GPUI | Mobile views. Sideloaded (own signing), not App Store. When it enters: ROADMAP TBD. TBD: GPUI packaging and signing? |
| later | Web | TBD: which renderer for the web deck? | Needs WebTransport relay (transport.md › Web) |
| no | Windows, Android | — | Not planned |

macOS, Linux, and iOS share one deck core and one app crate. Only the views differ: desktop workspace vs mobile screens (design-system patterns).

## Structure

```
lattice-deck (bin)                 thin NSH shell: window, wiring, live links (historical)
 ├─ lattice-deck-core              host: worker links, replicas, sessions model. No UI
 └─ lattice-deck-ui                component + layout library (historical NSH)
     ├─ tokens                     generated from docs/design-system/tokens.json
     ├─ components                 state glyph, buttons, styled lines, approval card,
     │                             worker / git / ports / files / tool tabs, chrome, mobile pieces
     ├─ workspace                  tab bar + `+` menu, split tree, pane frame + header,
     │                             empty-pane app picker, close confirmation, pane chords
     ├─ layout                     desktop (panels beside the workspace), mobile (one region
     │                             at a time, D41), responsive (600 pt)
     └─ examples/gallery           the canvas screens from fixtures; workspace PoC
later in deck core
 ├─ sync engine + local store      L2
 ├─ layout engine                  layout data + live state → screen tree
 ├─ app host (wasmtime)            runs app viewers (WASM) → view trees
 └─ view-tree interpreter          view-tree nodes → lattice-deck-ui components
```

The tree above is the legacy NSH structure. TBD: which crate holds the GPUI adapter (D67 › Open points)?

Components take props (plain structs) and report events through closures. They read no global state, fixtures, or network, and no name is app-specific (`styled_lines` serves terminals, logs, and diffs). The deck composes the shell from them; the view-tree interpreter (`lattice-deck`, `interp`) draws each pane from its viewer's tree. M1 PoC: the deck runs viewers itself (`link`); TBD: move the app host and layout engine to `lattice-deck-core`.

## Renderer usage (GPUI, D67)

1. **Pure Rust only.** No JS, no TS.
2. **Terminal**: the deck receives the parsed terminal state (screen, scrollback), not PTY bytes (06-apps.md › Sync to viewers). It draws styled rows (`styled_lines`). Key input goes out as the `input` action. TBD: does the GPUI adapter draw terminal rows itself, and at what throughput?
3. **Theme**: map `tokens.json` into the GPUI adapter's styles (colors, Inter / JetBrains Mono, spacing, radii). Dark only in v1.
4. **UI library**: `lattice-deck-ui` holds every component (tokens, buttons, tabs, pane header, styled lines, inputs, panels) and the desktop and mobile layouts. Its `examples/gallery` shows the wiring with fixture data. The deck and, later, the view-tree interpreter use it. App crates do not depend on it: viewers are WASM and emit view trees.
5. **All feature UI comes from apps**: viewers are WASM from the M1 PoC (D42) and emit our view tree; the GPUI adapter maps it to GPUI elements (D67).
6. Native look differs per platform. Tokens apply; pixels may not match the canvas exactly.

## View-tree protocol

- The viewer holds the instance state and applies changes (06-apps.md, Runtimes). Viewers are pure: `render(state) -> ViewTree`, `handle(state, ui_event) -> [Action]` (`lattice_app::view::Viewer`). TBD: viewer UI state beyond the viewer's own memory.
- A tree is a flat list of nodes `{key, parent, widget}`. A parent comes before its children; children draw in list order. Keys are the viewer's, unique in the tree; events name the node by key.
- Vocabulary v0 (`lattice_app::view::Widget`): `Column` and `Row` (gap as a token step, grow), `Text` (text, tone), `Lines` (monospace rows of runs, cursor), `Terminal` (rows that take the keyboard), `Button`, `Input` (one line, submits and clears).
- A run has a tone, an optional background tone, and bold, dim, italic, underline. Tones are token roles, except `Rgb`: a color the app's data names (256-color and true-color terminal output), drawn as given.
- Events v0: `Press` (button), `Submit(text)` (input), `Key` (terminal; key name and modifiers), `Resize{cols, rows}` (terminal: the cells that fit its box, on first layout, a split, or a window resize).
- Rows keep a monospace grid, as iTerm draws them: a Private Use Area glyph (prompt icons, from the bundled Symbols Nerd Font Mono) takes one cell, a wide glyph (CJK, emoji) two, any other non-ASCII glyph one; combining marks stay with their base.
- The interpreter makes elements again only when the tree's shape changes (keys, parents, widget kinds, container props); other props update in place, so focus and drafts survive state updates.
- The vocabulary is a versioned API: enums only grow at the end (postcard tags). Planned: list, table, markdown, diff, toggle, chart, image.
- Terminal size: the interpreter measures the terminal's box and an invisible sample row (`cell_probe`), then sends `Resize`; the terminal viewer sends `resize` when it differs from the state.

## Local store

- Instance states with their `version`, for fast reopen.
- App packages installed on this deck (06-apps.md › Distribution).
- Doc replicas (Loro) for user meta.
- Blob cache (content-addressed).
- Encrypted at rest with the user content key; key wrapped by macOS Keychain.

## Risks

- GPUI 0.3 is pre-1.0. API churn expected. GPUI stays inside the deck renderer adapter; `lattice-deck-model` never names it (D67).
- TBD: verify sideload (development / ad-hoc) `.ipa` packaging for iOS with GPUI.
- TBD: terminal VT coverage and throughput under heavy output in the GPUI adapter.
- Historical (NSH, superseded by D67): NSH 0.7.0 was pinned `=0.7.0` and verified on macOS and the iOS simulator on 2026-11-25. Its `Terminal` element used its own ANSI palette, so `styled_lines` drew styled runs instead.
