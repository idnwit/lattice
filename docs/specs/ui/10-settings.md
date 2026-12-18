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
