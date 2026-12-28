# Tokens

Values live in [tokens.json](tokens.json). This file explains usage. Never hard-code these values.

## Surfaces and text

| Token | Hex | Use |
|---|---|---|
| `bg/0` | `#0A0C0D` | App ground, terminal |
| `bg/1` | `#101315` | Panels, title bar, status bar |
| `bg/2` | `#161A1D` | Hover, inputs, raised |
| `bg/3` | `#1D2226` | Selected row, active tab |
| `line` | `#22282C` | Dividers, pane gutters |
| `line/subtle` | `#1A1F22` | Row separators inside a list |
| `line/strong` | `#2E353A` | Control borders, overlays |
| `fg` | `#E4E7E9` | Primary text, output |
| `fg/term` | `#C9CED2` | Terminal body, unselected rows |
| `fg/muted` | `#9AA3A9` | Labels, secondary |
| `fg/dim` | `#838C93` | Meta, hints. Minimum for readable text (≥ 4.5:1) |
| `fg/faint` | `#4A5359` | Line numbers, disabled marks. Never body text |
| `accent` | `#5CC8E8` | Focus, cursor, primary action |
| `accent/ink` | `#04161C` | Text on an accent fill |

Accent is user-selectable: `#5CC8E8` (default), `#E8A33D`, `#9BE36B`, `#B48CFF`.

## State: shape + hue, never hue alone

| State | Hex | Glyph | Meaning |
|---|---|---|---|
| online | `#46C46E` | filled dot 7–8px | Worker reachable, direct P2P |
| relay | `#46C46E` | hollow ring, 1.5–2px stroke | Reachable via relay |
| agent | `#B48CFF` | diamond (square rotated 45°) 6–7px | Agent running |
| waiting | `#E8A33D` | vertical bar 3×10px | Needs input or approval. Link `stalled` ([specs/ui/pairing-connectivity.md](../specs/ui/01-pairing-connectivity.md)) |
| error | `#F26D6D` | filled square 7–8px | Exit ≠ 0, link lost |
| offline | `#6B747B` | hollow ring, dim | Worker asleep |
| idle | `#838C93` | hollow ring | Agent idle |

TBD: the canvas labels offline `#5A6369` but draws its ring in `#6B747B`. Which is canonical?

Relay RTT level ([specs/ui/pairing-connectivity.md](../specs/ui/01-pairing-connectivity.md)). Glyph: 3 signal bars, so it never looks like a link dot or ring. Each level differs in the number of filled bars, not only hue. Unfilled bars are 1px outlines in `fg/dim` (5.5:1 on `bg/1`, above the 3:1 non-text minimum). Thresholds 50 ms and 150 ms are proposed.

| Level | Hex | Glyph | Meaning |
|---|---|---|---|
| `rtt/good` | `#46C46E` | 3 of 3 bars filled | RTT < 50 ms |
| `rtt/fair` | `#E8C15A` | 2 of 3 bars filled | RTT 50–150 ms |
| `rtt/poor` | `#F26D6D` | 1 of 3 bars filled | RTT > 150 ms |
| `rtt/down` | `#F26D6D` | 3 empty bars with a cross | Down or unregistered |

Contrast on `bg/1`: `#46C46E` 8.3:1, `#E8C15A` 10.8:1, `#F26D6D` 6.4:1. TBD: bar sizes (proposed: 3 bars on the 16px icon grid, heights 4/7/10px, 2px wide, 1px gap)?

A tab or session shows the glyph of its busiest child. Priority: waiting > error > agent > online/relay > idle > offline. TBD: confirm priority order.

Git marks: `M` `#E8C15A`, `A` `#46C46E`, `D` `#F26D6D` (deleted path also struck through).

Modified setting: no state hue. A 2px `fg/muted` left bar and the text `modified · default <value>` carry it (components.md › Settings row).

## Terminal ANSI 16 (tuned for `bg/0`)

| 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|
| `#1D2226` | `#F26D6D` | `#46C46E` | `#E8C15A` | `#5C9DFF` | `#B48CFF` | `#5CC8E8` | `#C9CED2` |
| **8** | **9** | **10** | **11** | **12** | **13** | **14** | **15** |
| `#4A5359` | `#FF9494` | `#7BDC97` | `#F5D88A` | `#8CB9FF` | `#CFB4FF` | `#8FDCF2` | `#F4F6F7` |

## Typography

| Token | Spec | Use |
|---|---|---|
| `title` | Inter 20/28 600 | Screen titles |
| `heading` | Inter 14/20 600 | Panel headings |
| `body` | Inter 13/18 400 | Default UI text |
| `label` | Inter 11/16 600, +0.08em, uppercase | Section labels (`CHANGES`) |
| `mono/term` | OpenMono Nerd 13/20 400 | Terminal |
| `mono/ui` | OpenMono Nerd 12/16 500 | Paths, worker names, tabs |
| `mono/meta` | OpenMono Nerd 11/14 400, `fg/dim` | Hashes, latency, durations |

- **Inter**: chrome, labels, panels. Tabular numerals on.
- **OpenMono Nerd**: terminal, paths, hashes, keys — anything a user might copy.
- Every OpenMono Nerd glyph takes one cell, including arrows and Private Use Area Nerd Font icons.
- The deck bundles the TTF files at [`crates/hosts/deck-gpui/assets/fonts/openmono-nerd/`](../../crates/hosts/deck-gpui/assets/fonts/openmono-nerd/): SIL OFL 1.1, plus per-icon-set licenses (see `NERD-FONTS.md`). Canvas: Foundations › Terminal specimen.

## Spacing (4px grid)

`sp/1` 4 · `sp/2` 8 · `sp/3` 12 · `sp/4` 16 · `sp/6` 24 · `sp/8` 32 · `sp/12` 48.

## Density (row heights)

| Token | px | Use |
|---|---|---|
| `row/xs` | 22 | Status bar, file tree |
| `row/sm` | 28 | Tabs, pane header, list rows |
| `row/md` | 32 | Inputs, buttons, title bar |
| `row/key` | 40 | Mobile extra-keys row |
| `row/touch` | 44 | Every tap target on mobile |

## Radius

`r/0` panes · `r/3` controls · `r/6` overlays · `r/12` mobile sheets and cards.

## Elevation and focus

- No shadows in-window. Elevation = one step lighter surface + 1px `line/strong`.
- Overlays only (palette, menus, sheets): `0 8px 24px #000a`, over a `scrim` (`#00000088`) backdrop.
- Focused pane: 1px inset `accent` ring. The only thing that glows.
- Active tab: `bg/3` + 2px `accent` top. Active tool tab: 2px `accent` bottom. Active row: 2px `accent` left.

## Motion

| Event | Duration |
|---|---|
| Hover | 80ms |
| Split / resize | 120ms |
| Sheets | 200ms |
| Terminal content | 0 — nothing animates inside a terminal |

Layout constants (`layout` in `tokens.json`): `hairline` 1px · `dialog/width` 480px · `palette/width` 520px · `rail/width` 52px · `panel/worker` 236px · `panel/tools` 300px · `title/height` 36px · `status/height` 24px · `settings/control` 320px.

## Icons

16px grid, 1.5px stroke, round caps and joins, `currentColor`. Decorative icons get `aria-hidden="true"`.
Set (`signal-bars` included for the Relay RTT level): `terminal`, `split-v`, `split-h`, `git-branch`, `folder`, `worker`, `agent`, `pair-qr`, `cloud-sync`, `p2p-link`, `search`, `new`, `gear` (Settings button), `sliders` (Settings tab), `lock` (read-only value), `signal-bars` (Relay RTT level). TBD: add the last four to the Foundations artboard.
Source SVGs: Foundations artboard on the canvas.
