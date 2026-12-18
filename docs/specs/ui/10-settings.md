# 10 — Settings

Status: draft
Owns: the deck Settings tab (`⌘,` / rail `⚙` button), navigation tree, and worker settings page.

Abstract: Settings opens as a workspace-level tab in the deck. It groups deck preferences (`Appearance`, `Keyboard`), paired `Workers`, and installed `Apps`. Each worker page shows read-only worker identity and link details or an explicit `no-content` empty state when no configurable worker settings are available.

## Entry and structure

- ST-1: Activating the rail `⚙` button or pressing `⌘,` opens or focuses the `Settings` tab.
- ST-2: The rail `⚙` button uses the same selected treatment (`bg/2`, `line/strong`, 2px `fg/muted` left bar) while the `Settings` tab is active.
- ST-3: The Settings view has a left navigation tree (`Appearance`, `Keyboard`, `Workers ▾`, `Apps ▾`) and a right content pane.

## Worker settings page

- ST-4: Selecting a worker under `Workers` shows that worker's read-only notice, peer id, and link status when available.
- ST-5: When a worker or section has no configurable settings yet, the content pane renders an explicit `no-content` empty state (`No settings available`) rather than a blank pane.
