# 04 — Port forwarding

Status: draft
Owns: port detection, the port list, forward lifecycle, conflicts.
Tunnel design: [architecture/16-tunnel.md](../architecture/16-tunnel.md). Capabilities: [caps/ports.md](../caps/ports.md), [caps/deck-ports.md](../caps/deck-ports.md). Decisions: D60, D63.

## Summary

Forwards map a worker port to a deck `localhost` port. The port list belongs to the project (12-projects.md).
Enabled or disabled is per deck. The ports panel is the built-in `ports` app, built on capabilities.

## Behavior

1. `latticed` auto-detects TCP listeners of the processes in the project's sessions. They appear dimmed (`off`, `auto-detected`) until enabled.
2. User can pin a manual forward: `+ Forward port… ⌘⇧P`. Pinned forwards show `pinned`.
3. Local port defaults to the remote port. User may remap (`:5432 → localhost:15432`).
4. Local port in use on this deck → state `conflict`, meta `local :8080 in use`. Stays off; the toggle is disabled.
5. `Enable all` / `Disable all` act on every non-conflicting row, on this deck only.
6. The saved port list (pins, remaps) follows the project: any device sees it. The enabled set does not: each deck keeps its own.
7. Opening a `localhost` link from a terminal forwards the port automatically if needed, on this deck only. This is a deck host action of the user, not an app forward.
8. Session row shows `⇄ n` = ports enabled on this deck for its project. Status bar shows `⇄ n ports`. TBD: move `⇄ n` to the project row (design-change.md)?
9. Mobile: live ports open in the in-app browser. Long-press copies the URL. The in-app browser for forwarded ports needs iOS 17+ and works in the foreground only (architecture/19-deck-proxy.md › iOS).
10. A deck listener binds `127.0.0.1` only, never `0.0.0.0`.
11. Apps never create forwards themselves. An app opens its own declared port in a browser view (architecture/19-deck-proxy.md › App browser). The `ports` app forwards through `dev.lattice.deck.ports` (caps/deck-ports.md).
12. A public port (ingress) opens only after explicit user confirmation. No app can open one (architecture/17-ssh-ingress.md › Ingress).
13. TBD: design canvas and simulator update (design-change.md): ports list per project, per-deck enabled state, the ingress confirmation.

## States

Per deck. Never sent to the worker.

| State | Color | Meaning |
|---|---|---|
| live | online | Forward active on this deck |
| off | `fg/dim` | Detected or saved, not active on this deck |
| conflict | error | Local port taken on this deck |

## Data

| Data | Lives in | Shared |
|---|---|---|
| Detected listeners | Worker stream `prj/<prj>/ports` | All decks |
| Saved list (pins, remaps) | The `ports` app's runner state, persisted to its worker KV (caps/kv.md) | All decks |
| Enabled set | Device KV on each deck (caps/deck-ports.md) | No |
| Listener state, connection count | Deck listener engine | No |

## Open questions

- TBD: UDP support?
- TBD: forward from a pane on another worker — which project owns it? (designs show `gpu-02 · relay` row inside `api-server`)
