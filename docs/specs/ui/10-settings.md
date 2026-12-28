# 10 — Settings

Status: draft
Owns: the deck Settings view (`⌘,` / rail `⚙` button) and the separate per-worker Settings view (bottom of the worker panel).

Abstract: Deck Settings and Worker Settings are separate views, neither rendered as a workspace tab. Deck Settings sits at the same level as a worker in the worker rail (`Appearance`, `Keyboard`, `Apps ▾`). Worker Settings sits at the same level as projects in the worker panel and shows that worker's read-only identity, link details, or an explicit `no-content` empty state.

## Deck settings

- ST-1: Activating the rail `⚙` button or pressing `⌘,` switches the main view directly to Deck Settings (`Appearance`, `Keyboard`, `Apps ▾`) with no workspace tab bar.
- ST-2: The rail `⚙` button uses the same selected treatment (`bg/2`, `line/strong`, 2px `fg/muted` left bar) while Deck Settings is active.
- ST-3: Deck Settings never mixes worker-specific pages into its navigation tree.

## Worker settings

- ST-4: The bottom of the worker panel carries a `Worker settings` entry at the same level as projects; activating it switches the center view directly to that worker's settings with no workspace tab bar.
- ST-5: Worker settings shows that worker's read-only notice, peer id, and link status when available, plus an explicit `no-content` empty state (`No settings available`) when no configurable settings exist yet.

## App settings and capability disclosure

- ST-6: App capability and resource disclosures are never rendered inline in the app picker, viewer pane headers, or tools-panel section headers.
- ST-7: App chrome surfaces expose a `⚙` settings icon button that opens that app's page under `Deck Settings` -> `Apps ▾` (never hover-gated per FR-17 of [00-frame.md](00-frame.md)).
- ST-8: Each app settings page shows the app's identity and version, its declared capabilities and resources from the manifest, and its deck-local settings (or the `No settings available` empty state when none exist).

## App settings rows

| Part of a row | Source |
|---|---|
| Key id | `<app id>.<name>` |
| Title, description, bounds, default | Manifest of the app package built into the deck |
| Value | The stored override, else the default |
| Step of `dev.lattice.terminal.scroll_speed` | 25 |
| Step of any other setting | 1 |

- ST-49: The `Terminal` page shows one Settings row with a stepper per bounded `int` setting, ordered by name.
- ST-50: Decrease and increase change the value by one step and clamp it to the bounds.
- ST-51: Decrease is disabled at the lower bound, and increase at the upper bound.
- ST-52: A row whose value is not the default shows `modified · default <value>` and `Reset`.
- ST-53: `Reset` removes the override.
- ST-54: The three buttons are focus stops labeled `Decrease <title>`, `Increase <title>`, and `Reset <title>`.
- ST-55: When a press disables or removes its own button, focus moves to an enabled stepper button of the row.
- ST-56: The key id is a focus stop that is selected whole while focused, and the `copy` chord copies it.
- ST-57: A change applies at once to every open viewer of the app, without recreating it.

## Storage

```toml
"dev.lattice.terminal.font_size" = 16
"dev.lattice.terminal.scroll_speed" = 150
```

- ST-58: Overrides are stored in `<data_dir>/app-settings.toml`, one entry per quoted key id.
- ST-59: A write leaves out every setting whose value is the default.
- ST-60: A write replaces the file atomically.
- ST-61: A failed write keeps the change for this run and shows the SC-24 error of [11-shortcuts.md](11-shortcuts.md) above the rows.
- ST-62: The file is read once at start.
- ST-63: An unreadable file or an invalid value falls back to the default and is logged without the value.
- ST-64: A write keeps every unknown key, and the invalid value of every setting the user has not changed or reset.
- ST-65: Before the first write after such a fallback, the deck copies the file on disk at that time to `app-settings.toml.bak`.
- ST-68: A file that no longer exists then needs no copy.
- ST-66: If that copy cannot be made, the deck does not replace the file and shows the same error.
- ST-67: The deck never reads `settings.toml` or `deck/settings.toml`, which older versions left in data dirs.

## Open questions

- TBD: which controls do `bool`, `enum`, `string`, `path`, list, and map settings use?
- TBD: how does the page show the identity, version, and capabilities of ST-8?
