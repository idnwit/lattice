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
