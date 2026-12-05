# Deck ports

Status: draft
Owns: the viewer-facing deck listener capability and app-browser connectivity contract.
Capability id: `dev.lattice.deck.ports`, version 1. Side: viewer.

## Design

Deck ports manage loopback forwarding on the viewing device.

```text
viewer ── listen/unlisten ─▶ this deck listener
worker loopback service ◀── tunnel ── 127.0.0.1:<local_port>
```

1. Forward enablement is per deck.
2. Listeners bind `127.0.0.1` only.
3. Listener state never goes to the worker.
4. The enabled set is owned by the deck listener engine, not app KV.
5. Worker listener detection is a separate contract in [../core/ports.md](../core/ports.md).
6. Browser host views use per-view authenticated proxying rather than a persistent app-visible forward.

## Details

### Permission

```toml
[caps."dev.lattice.deck.ports"]
version = 1
forward = ["{project}"]
```

1. `forward` currently permits forwarding any worker loopback port.
2. Despite the manifest shape, the authority is worker-wide rather than project-narrow.
3. Install review must display that broad meaning.
4. TBD: Should forwarding narrow to detected listeners and explicit pins?
5. The worker checks the grant on every tunnel open.
6. The worker does not inspect another app's KV to authorize forwarding.

### Methods

| Method | Effect on this deck |
|---|---|
| `listen(port, local_port)` | Bind loopback local port and connect it to worker loopback `port` |
| `unlisten(port)` | Close the listener for `port` |
| `toggle(port)` | Listen with the default local port, or unlisten |
| `open_all()` | Enable every non-conflicting port in the current list |
| `close_all()` | Disable every listener owned through this app interface |

1. Methods affect only the deck where the viewer runs.
2. They do not change worker state.
3. `open_all` skips conflicting ports.
4. TBD: What exactly defines the default local port?
5. TBD: Does `close_all` close only rows visible to this app or every listener of the project?

### Need

| Need | Env value |
|---|---|
| `DeckPorts::listeners()` | `Got<&DeckListeners>` |

Each row exposes:

| Field | Meaning |
|---|---|
| `port` | Worker loopback port |
| `enabled` | Whether this deck has a listener enabled |
| `state` | `live`, `off`, or `conflict` |
| `connections` | Current connection count |

1. `live` means the local listener is bound and available.
2. `off` means no local listener is active.
3. `conflict` means the requested local port is unavailable.
4. TBD: Does a row expose the chosen `local_port`?
5. TBD: Are connection counts exact or saturating?

### Persistence boundary

```text
ports app state + worker KV:
  pins, ordering, display metadata, desired saved list

deck listener engine host store:
  enabled set per project on this deck
```

1. Saved pins and remaps belong to app runner state, persisted through worker KV.
2. Enabled forwarding belongs to the deck listener engine.
3. Apps read engine state through `DeckPorts::listeners()`.
4. Apps must not write the enabled set to Deck KV as a substitute.
5. On deck restart, the engine rebinds its stored enabled set.
6. TBD: What is the exact host-store schema and migration contract?

### Connection behavior

1. One accepted local connection produces one tunneled byte connection to the worker.
2. The remote target is worker loopback only.
3. Non-loopback targets are refused.
4. An ungranted tunnel is reset before bytes reach the target.
5. TBD: May a user manually forward a non-loopback host in a future product contract?

### Browser connectivity

`View::browser(port, path)` uses the deck proxy rather than requiring a separate app-managed forward.

| `Port` form | Worker allows when |
|---|---|
| `Named(name)` | The port is declared by the viewing instance |
| `Detected` | The instance process tree has exactly one listener |
| `Fwd(port)` | The instance holds the forward grant |

1. Each browser view receives an isolated data store.
2. Cookies and storage never cross views, workers, or instances.
3. Each view receives a random per-view proxy token.
4. Proxy connections without a valid token are refused.
5. Proxy targets must resolve only to worker loopback.
6. TBD: What HTTP status or error page represents refusal?

### Platform availability

| Platform | Browser forwarding |
|---|---|
| macOS 14+ | Available |
| iOS 17+ | Available |
| iOS 15–16 | In-app browser forwarding unavailable |

1. On iOS, listeners are foreground-only.
2. When the deck returns to the foreground, listeners bind again.
3. TBD: What does product UI show on iOS 15–16?
4. TBD: Is a hidden loopback fallback ever needed on desktop?

### Appropriate uses

| Use | Pattern |
|---|---|
| Manual forward toggle | `cx.call::<DeckPorts>().toggle(port)` |
| Forward dashboard | Combine `Ports::listeners()` and `DeckPorts::listeners()` |
| Embedded dev server | `View::browser(Port::Named("web"), path)` |
| Open in external browser | TBD: Which capability owns external URL opening? |

### Invariants

1. Deck listeners bind loopback only.
2. Listener state and enabled sets never reach the worker.
3. An ungranted forward is reset.
4. Browser proxy tokens bind one view to one principal.
5. Browser views share no cookies or storage.

### Open questions

- TBD: What are exact local-port allocation and conflict rules?
- TBD: How are IPv4 and IPv6 loopback listeners represented?
- TBD: How many concurrent listeners and connections may one app create?
- TBD: Can apps distinguish user-disabled, engine-disabled, and conflict states?
- TBD: Which capability opens a forwarded URL in an external browser?
- TBD: How are per-view proxy tokens generated, rotated, and invalidated?
- TBD: Which SDK primitive supports reverse forwarding from worker to a deck service?
