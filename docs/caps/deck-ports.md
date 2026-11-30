# Capability: deck ports

Status: draft
Owns: the deck listener engine as seen by apps: per-deck forwards, their state, and the enabled set.
Id: `dev.lattice.deck.ports`, version 1. Sides: viewer (deck only). Internals: [16-tunnel.md](../architecture/16-tunnel.md), [19-deck-proxy.md](../architecture/19-deck-proxy.md). User-visible behavior: [specs/04-ports.md](../specs/04-ports.md). Decision: D60.

## Methods

| Method | Effect on this deck |
|---|---|
| `listen(port, local_port)` | Bind `127.0.0.1:<local_port>` and forward it to worker loopback `port` |
| `unlisten(port)` | Close that listener |
| `toggle(port)` | `listen` with the default local port, or `unlisten` |
| `open_all()` / `close_all()` | Act on every non-conflicting port of the list, on this deck only |

1. The engine binds loopback only, never `0.0.0.0`.
2. Each connection is one tunnel stream to the worker (16-tunnel.md › Wire).
3. Enabled or disabled is per deck (owner decision). The engine keeps this deck's enabled set per project in its own deck host store: not an app's device KV, never in the user Doc, never on the worker. Apps read it through the need below.
4. The saved port list (pins, remaps) is not this capability's. The `ports` app keeps it in its runner state, persisted to worker KV, through its own reducers (`cx.app().pin(p)`).

## Needs

| Need | Env value |
|---|---|
| `DeckPorts::listeners()` | `Got<&DeckListeners>`: per port, enabled or not, `live \| off \| conflict`, and a connection count |

This state stays on the deck. It is never sent to the worker.

## Permission

```toml
[caps."dev.lattice.deck.ports"]
version = 1
forward = ["{project}"]
```

1. `forward` allows any loopback port of the worker. It is worker-wide, not project-scoped. The install diff shows "forward any loopback port of the worker". TBD: narrow it to detected listeners and pins later?
2. The worker checks it on each `TunnelOpen` from the grant alone. It never reads another app's KV to authorize.
3. A third-party app that asks for it shows it in the install permission diff. The built-in `ports` app has it.

## Invariants

1. A listener binds only `127.0.0.1`. Check: test `a_deck_tcp_listener_binds_loopback_only`.
2. Listener state and the enabled set never reach the worker. Check: test `listener_state_stays_on_the_deck`.
3. A `TunnelOpen` from an `iid` without `forward`, or to a non-loopback host, is reset. Check: test `a_forward_without_grant_is_reset`.

## Open questions

- TBD: may a user forward a non-loopback host typed by hand?
