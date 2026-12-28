# Lattice Modular Design Reference (`design/`)

Split HTML/CSS/JS design reference aligned with [tokens.json](../tokens.json) and the Lattice Simulator.

## Rule: HTML First, Then Rust

Per [`.rules/design-change.md`](../../../.rules/design-change.md), UI/UX changes are designed and reviewed in this `design/` HTML simulator **before** applying them to `crates/hosts/deck-gpui/`.

## Structure

- `shared/tokens.css` — CSS custom properties matching `tokens.json`.
- `shared/base.css` — Reset, typography (`Inter`, `OpenMono Nerd`), state glyphs (`shape + hue`), keyboard badges, and top preview nav.
- `shared/components.css` — Title bar (`36px`), worker rail (`52px`), worker panel (`236px`), worker card, tabs (`32px`) with adjacent `+`, panes (`1px` inset accent ring), tools panel (`300px`), status bar (`24px`), modals (`scrim` + `shadow.overlay`), and context menus.
- `shared/app.js` — Tab switching, right-click context menu preview, and the `Force kill tab` dialog.

## Pages (`pages/`)

| Page | Covers |
|---|---|
| [workspace.html](pages/workspace.html) | Desktop shell, cyan brand mark, disabled search entry and `∗` (unbuilt, IN-25), worker card (stats widget), projects/sessions, bottom `Worker settings`, 1-col rail collapse (`⌘B`), tabs + `+` + `▦n`, focused pane, terminal selection fill, new-lines button and clipboard notice (`specs/ui/12-terminal-overlays.md`), tools panel with `◨` hide toggle (`⌘⌥B`) in the title bar, status bar with merged sync state, project tree with carets and per-project `+ Session`, tab context menu (`Rename`, `Open in new window`, `Close`, `Force kill`) and the `Force kill tab` dialog (`⌘⇧W`) |
| [windows.html](pages/windows.html) | Detached windows (`specs/ui/14-windows.md`): session window, tab window, link lost, the `Shown in another window` placeholder with `Bring back`, and both tab menu forms |
| [add-worker.html](pages/add-worker.html) | Empty state + Add worker dialog: the command for the worker, then the pair info field with `Connect` (`bg/1`, `scrim` backdrop) |
| [add-worker-states.html](pages/add-worker-states.html) | Add worker dialog states: opened with the command and the pair info field, connecting with the seconds left, failed (`specs/ui/09-add-worker.md`) |
| [app-picker.html](pages/app-picker.html) | Open app picker (`↑↓` / `Enter` / `Esc`) and Tab / Session utility context menus |
| [settings.html](pages/settings.html) | Deck Settings tab (`⌘,` / rail `⚙`), deck-only tree (`Appearance`, `Keyboard`, `Apps ▾`), editable Keyboard page (idle, changed, recording, warning, refused, not saved; IN-24), editable Terminal page (default, modified, at a bound, not saved), `no-content` empty state |
| [worker-settings.html](pages/worker-settings.html) | Per-worker Settings view (opened from bottom of Worker panel), read-only worker card + `no-content` empty state |
| [worker-stats.html](pages/worker-stats.html) | Worker stats widget states: collapsed, near full, no reading, expanded disk list, collapsed-rail tile |
