# lattice-deck-ui

Lattice deck UI library on NSH (pure Rust): tokens, components, and layouts (D39).

## Responsibilities

- Exposes the design tokens as Rust constants ([`tokens`]), generated at build time by
  `build.rs` from `docs/design-system/tokens.json`, the only source.
- Bundles the fonts of the `mono` stack ([`fonts`]).
- Provides components: state glyph, buttons, styled lines, approval card, worker, git, ports,
  files, tool tabs, chrome, mobile pieces ([`components`]).
- Provides the workspace: tab bar with the `+` menu, split tree, pane frame and header, app
  picker, close confirmation, pane chords ([`workspace`]).
- Provides the Settings tab: scope switch, tree, Settings row, and the Connectivity page with
  the direct switch ([`settings`]). The Add worker dialog is a paste field for connect info.
- Lays out desktop, mobile (one region at a time, D41), and responsive screens ([`layout`]).

Not responsible for:

- Fixtures, networking, global state, or app-specific names. The deck (`lattice-deck`)
  composes the components.
- Mapping WASM viewer output (nodes: key, parent, widget, props) onto components: the
  view-tree interpreter in `lattice-deck` (`bins/deck/src/interp.rs`) does it
  (`docs/architecture/05-deck.md` › View-tree protocol).

## Design

Components take props (plain structs and values) and report events through closures, like a
React component library. `examples/gallery` shows the wiring with the design canvas' fixture
data.

| Module | Contents |
|---|---|
| [`tokens`] | Generated from `docs/design-system/tokens.json`. |
| [`fonts`] | Bundled fonts of the `mono` stack; call [`fonts::register`] once at start. |
| [`style`] | Type styles and small layout helpers over tokens. |
| [`components`] | Reusable widgets. |
| [`workspace`] | Tabs, splits, panes. |
| [`settings`] | Settings tab, Settings row, Settings › Connectivity. |
| [`layout`] | [`Shell`], [`Panel`], [`Panels`], [`Regions`], [`responsive_layout`]. |

A [`Shell`] names the parts; each part is a render closure, called again when the layout
changes. [`responsive_layout`] picks [`Layout::for_width`]: mobile below 600 points.

## Usage

```rust,no_run
use lattice_deck_ui::style::spacer;
use lattice_deck_ui::{Panel, Panels, Region, Regions, Shell, fonts, responsive_layout};
use nsh_core::prelude::View;

fn deck_view() -> View {
    fonts::register();
    let shell = Shell::new(spacer)
        .left(Panel::new("Sessions", 288.0, "mod+b", spacer))
        .status(spacer);
    responsive_layout(shell, Panels::new(false, false), Regions::new(Region::Workspace))
}
```

## Invariants

- No hard-coded color, size, or timing that exists in `tokens.json`: read [`tokens`].
- State is shape plus hue, never hue alone.
- Mobile tap targets are at least [`MIN_TAP_TARGET`] points tall.
