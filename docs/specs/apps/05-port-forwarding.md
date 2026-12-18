# App: port forwarding

Status: draft
Owns: the design and implementation contract of the built-in ports app.

Abstract: the ports app manages forwards between a worker and a deck. It is an ordinary app on the port contract of [../app_sdk/06-ports.md](../app_sdk/06-ports.md), which owns declared ports, detected listeners, forward lifecycle, and deck listeners. User interaction follows the generic mechanisms of the ui layer.

```mermaid
flowchart LR
    worker["worker"] -- "project listener rows" --> synced["synced state (same on every deck)"]
    deck["deck"] -- "listener engine" --> local["deck-local forward state (this deck only, never sent to the worker)"]
    viewer["viewer"] -- "deck-local host call: enable / disable / toggle / open-all" --> engine["deck listener engine"]
    viewer -- "worker rpc: pin / remap" --> runner["runner"] --> appstate["project app-state dir (fs)"]
```

Design requirement: forwarding works in both directions.

| Direction | Meaning | Status |
|---|---|---|
| Worker to deck | A deck-local `localhost` port forwards to a worker loopback port | Owned by [../app_sdk/06-ports.md](../app_sdk/06-ports.md) |
| Deck to worker (reverse) | A worker-side listener forwards to a service on the deck | Required; open question of [../app_sdk/06-ports.md](../app_sdk/06-ports.md) |

| Item | Value |
|---|---|
| Id | TBD: `dev.lattice.ports-app`? Note: `dev.lattice.ports` names the port contract, not the app |
| Kind | TBD |
| Instance mode | `project` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) |
| Spawn | none |
| Contracts | [../app_sdk/06-ports.md](../app_sdk/06-ports.md), [../app_sdk/05-app-state.md](../app_sdk/05-app-state.md) |

1. Pins and remaps belong to the bound project; the runner stores them durably in its project `app-state` directory and mirrors them into synced state.
2. The local binding belongs to the deck per [../app_sdk/06-ports.md](../app_sdk/06-ports.md).
3. The app declares explicit manifest capability permissions for `ports` and `app-state` `fs` once those manifest schemas land.

## App-level behavior

Lifecycle methods, port forms, states, and conflict semantics are owned by [../app_sdk/06-ports.md](../app_sdk/06-ports.md) and are not restated here.

1. Detected listeners are candidates; pinned forwards are configured intent per PT-27 of [../app_sdk/06-ports.md](../app_sdk/06-ports.md).
2. Enabling all applies only to non-conflicting candidates; disabling all applies to every active forward of this interface.
3. The local port defaults to the remote port; an explicit local port remaps per [../app_sdk/06-ports.md](../app_sdk/06-ports.md).
4. Pins and remaps are app data: the runner persists them in its project `app-state` directory via `fs` per [../app_sdk/05-app-state.md](../app_sdk/05-app-state.md).
5. The app never duplicates the enabled-forward set in `app-state` per PT-29 of [../app_sdk/06-ports.md](../app_sdk/06-ports.md).
6. The runner reads its pins back from its project `app-state` directory after a restart.

## Reverse forwarding (deck to worker)

1. Required as a design goal: a process on the worker must be able to reach a service on the deck.
2. The mechanism is an open question of [../app_sdk/06-ports.md](../app_sdk/06-ports.md); this spec invents no schema.
3. TBD: does the reverse enabled set sync through the runner or stay per deck?

## Open questions

- TBD: what are the app action names for pin, enable, disable, and remap?
- TBD: which typed state path carries the app's pins and display metadata?
- TBD: how does the app present an unavailable local port (the `conflict` state of [../app_sdk/06-ports.md](../app_sdk/06-ports.md))?
- TBD: what does the app show when a worker listener exits (see [../app_sdk/06-ports.md](../app_sdk/06-ports.md) open questions)?
- TBD: which component owns a forward when the pane is on another worker?
