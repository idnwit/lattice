# 07 — Keyboard

Status: draft
Owns: the canonical chord map, platform mapping, mobile keys, chord conflicts, and input-loss label presentation.

Abstract: this file is the single source for chords and for input-loss labels such as `ctrl+c`, `enter`, and `(empty line)`. Other UI/UX files link here; they do not keep separate chord tables.

Keyboard behavior is one canonical interaction contract with platform-specific mapping.

| Principle | Contract |
|---|---|
| Canonical chords | Every action has one semantic chord table entry |
| Platform mapping | macOS/iOS keyboard differences map explicitly |
| Focus-aware | Chords resolve by focused region and pane state |
| Discoverable | Every chord has a visible UI path |
| Input loss | Destructive chord behavior is labeled when input is at risk |

## Platform mapping

- Chords use macOS glyphs.
- On Linux and Windows, `⌘` maps to `Ctrl`.
- TBD: is the mapping confirmed, and does it conflict with terminal control keys?

## Global

| Chord | Action |
|---|---|
| `⌘K` | Command palette |
| `⌘1–9` | Select worker |
| `⌘J` | Jump to session |
| `⌘B` | Toggle sessions panel |
| `⌘T` | New session or tab — conflict pending |
| `⌥T` | New terminal from `+` menu |
| `⌘⇧A` | New agent |
| `⌘,` | Settings |

TBD: `⌘T` is shown as both new session and new tab — which one is it? TBD: should `⌘1–9` worker selection follow rail-press rules?

## Panes and workspace

| Chord | Action |
|---|---|
| `⌘D` | Split right |
| `⌘⇧D` | Split down |
| `⌥←` `⌥→` | Move focus |
| `⌘W` | Close pane |
| `⌘⇧W` | Force kill focused tab |
| `⌘⇧↵` | Zoom pane |
| `esc` | Restore split in zoom |

## Tools and files

| Chord | Action |
|---|---|
| `⌘⇧E` | Files |
| `⌘⇧G` | Git |
| `⌘⇧P` | Ports / forward a port |
| `⌘↵` | Commit in Git; Send in agent composer |
| `⌘S` | Save file |

File and terminal interactions without chords:

- Double-click opens a file as a tab. Drag opens split drop zones.
- Right-click opens context menus.
- `↵` on a hovered terminal link opens a browser tab.
- `Space` opens an image preview fullscreen. Mobile long-press opens file and tab action sheets.

## Agents

| Chord | Action |
|---|---|
| `⌘.` | Toggle TTY and Visual |
| `Y` | Allow approval |
| `A` | Always allow approval |
| `N` | Deny approval |
| `esc` | Interrupt agent |
| `⌥Space` | Toggle voice input |
| `⌘V` | Paste image into agent |

TBD: should `Y/A/N` apply only when an approval has focus?

## Settings

Active only while the Settings tab has focus.

| Chord | Action |
|---|---|
| `⌘F` | Focus search |
| `⌘⇧S` | Toggle User and This deck scope |
| `⌘⇧,` | Open TOML view |
| `⌘⇧C` | Copy `lattice config set` command |
| `⌘⌫` | Reset focused row to next scope down |
| `↑` `↓` | Move in settings tree |
| `←` `→` | Collapse or expand tree node |

## Mobile extra keys

The extra-key row contains `esc tab ctrl alt ← ↑ ↓ →`.

- `ctrl` latches for one keystroke.
- Voice uses hold to talk, release to stop, and slide up to lock.

## Input-loss labels

Link notices name inputs by chord or action.

- A key shows its chord, such as `ctrl+c` or `enter`.
- An empty submit shows `(empty line)`.

TBD: what are the exact labels for keys and press events?

## Unresolved chords

- TBD: what is the right-panel toggle chord? (`⌥⌘B` is only a gallery placeholder.) TBD: what is the chord for path browse on settings `path` rows?
- TBD: what is the generic Copy action outside the settings command copy?
