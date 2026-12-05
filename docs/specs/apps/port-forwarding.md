# App: port forwarding

Status: draft
Owns: the design and implementation contract of the built-in ports app.
Capability contracts: [../app_sdk/core/ports.md](../app_sdk/core/ports.md), [../app_sdk/ui/deck-ports.md](../app_sdk/ui/deck-ports.md). UX: [../ui/files-ports-ide.md](../ui/files-ports-ide.md).

## Design

The ports app manages forwards between a worker and a deck. It is an ordinary app on two capabilities: detected listeners from the worker, and the deck-local listener engine. Apps never create forwards themselves; this app does.

```
worker ── prj/<prj>/ports stream ──▶ need Ports::listeners()     (same on every deck)
deck   ── listener engine ──▶ need DeckPorts::listeners()        (this deck only, never sent to the worker)
viewer ── cx.call::<DeckPorts>().toggle(port)                    (per-deck effect)
viewer ── cx.app().pin(port) ──▶ runner ──▶ worker KV            (shared intent)
```

Design requirement: forwarding works in both directions.

| Direction | Meaning | Status |
|---|---|---|
| Worker to deck | A deck-local `localhost` port forwards to a worker loopback port | Specified below |
| Deck to worker (reverse) | A worker-side listener forwards to a service on the deck | Required. Details TBD; never invent schema |

| Item | Value |
|---|---|
| Id | TBD: `dev.lattice.ports-app`? Note: `dev.lattice.ports` is the capability id, not the app id |
| Kind | TBD |
| Spawn | none |
| Capabilities | `dev.lattice.ports` (`read`), `dev.lattice.deck.ports` (`forward`), `dev.lattice.kv` (proposed) |

1. A forward maps a worker port to a deck-local `localhost` port. Only TCP is supported.
2. Forward intent (pins, remaps) belongs to the session and syncs through the runner. The local binding belongs to the deck.
3. The engine binds `127.0.0.1` only, never `0.0.0.0`.
4. The `forward` grant is worker-wide: any loopback port of the worker. The install diff shows "forward any loopback port of the worker".
5. Without the grant, an instance may still reach its declared ports and its process tree's listeners through `DeckProxy` (tunnel draft).

## Details

### Forward lifecycle (worker to deck)

Lifecycle rules are owned by this app spec.

| Rule | Source |
|---|---|
| Detected listeners are candidates; pinned forwards are configured intent | ports.md |
| The local port defaults to the remote port; an explicit local port remaps | ports.md |
| A local-port conflict keeps the forward inactive until resolved | ports.md |
| Enabling all applies only to non-conflicting forwards; disabling all applies to every active forward | ports.md |
| Per listener: `live \| off \| conflict` plus a connection count, on this deck only | `deck-ports` draft |

### Capability use

Proposed, from the capabilities draft:

| Action | Call | Effect |
|---|---|---|
| Enable | `DeckPorts::listen(port, local_port)` | Bind `127.0.0.1:<local_port>`, forward to worker loopback `port` |
| Disable | `DeckPorts::unlisten(port)` | Close that listener |
| Toggle | `DeckPorts::toggle(port)` | `listen` with the default local port, or `unlisten` |
| Bulk | `DeckPorts::open_all()` / `close_all()` | Act on the list, on this deck only |
| Pin or remap | `cx.app().pin(p)` | Runner reducer; persists pins to worker KV |

1. Enabled or disabled is per deck. The engine keeps the enabled set in its own deck host store: not the app's device KV, never on the worker.
2. On a deck restart the engine binds the enabled set again.
3. The runner reads its pins back through need `Kv::prefix("pins")` after a restart.

### Reverse forwarding (deck to worker)

1. Required as a design goal: a process on the worker must be able to reach a service on the deck. Example uses TBD.
2. TBD: everything else. See Open questions. No schema exists in the tunnel draft; do not invent one.

### Open questions

- TBD: reverse direction: which listener type runs on the worker, which target type names a deck service, and how the worker dials the deck?
- TBD: reverse direction: which principal may open one, and what grant does it need?
- TBD: reverse direction: does the enabled set sync through the runner or stay per deck?
- TBD: may a user forward a non-loopback host typed by hand (`deck-ports` draft)?
- TBD: narrow the worker-wide `forward` grant to detected listeners and pins later (tunnel draft)?
- TBD: is UDP supported?
- TBD: what are the action names for pin, enable, disable, and remap?
- TBD: which stream carries forwarding intent; which stream carries deck-local forward state, if any?
- TBD: what error represents an unavailable local port?
- TBD: what happens when the worker listener exits?
- TBD: which component owns a forward when the pane is on another worker?
