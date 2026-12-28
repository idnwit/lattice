# App: terminal settings

Status: draft
Owns: the settings of the built-in terminal app and which side applies each of them.

Abstract: the terminal package declares its settings in its manifest per [../app_sdk/07-settings.md](../app_sdk/07-settings.md). The viewer applies the font size, and the deck applies the scroll speed before the viewer sees a wheel event. Both change every open terminal at once.

```mermaid
flowchart LR
    value["resolved value on the deck"] -- "font_size: SettingsSnapshot" --> viewer["terminal viewer"]
    viewer -- "font_size property" --> widget["terminal_view node"]
    value -- "scroll_speed" --> host["deck scroll distance"]
    host -- "wheel events" --> viewer
```

| Key | Type | Bounds | Default | Scope | Applied by |
|---|---|---|---|---|---|
| `dev.lattice.terminal.font_size` | int, points | 8–32 | 13 | `user` | Viewer |
| `dev.lattice.terminal.scroll_speed` | int, percent | 25–400 | 100 | `user` | Deck |

## Font size

- TSET-1: The viewer draws its node with the `font_size` of its latest `SettingsSnapshot`.
- TSET-2: The viewer draws font size 13 when that snapshot has no readable `font_size` within the bounds.
- TSET-3: A changed font size keeps the scroll position and the selection of the viewer.
- TSET-4: The resize that follows a changed font size is an ordinary one, so TV-11 of [01-terminal-viewport.md](01-terminal-viewport.md) applies to it.
- TSET-5: A viewer of a package built before this rule draws font size 13 whatever the setting.

## Scroll speed

- TSET-6: `scroll_speed` is the scroll speed of VT-97 in [../app_sdk/01-view-tree-terminal-view.md](../app_sdk/01-view-tree-terminal-view.md).
- TSET-7: It scales history, alternate-screen, and mouse-mode scrolling alike.
- TSET-8: The deck resolves it from its own terminal package, so it also applies to a terminal package without that setting.
- TSET-9: At the value `100`, a terminal whose package has `WHEEL_ROWS` 3 scrolls three times the distance, per TV-65 of [01-terminal-viewport.md](01-terminal-viewport.md).

## Open questions

- None in version 1.
