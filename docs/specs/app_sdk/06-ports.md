# Ports

Status: draft
Owns: declared instance ports, detected project listeners, the worker listener capability, forward lifecycle, deck listeners, and browser connectivity.

Abstract: ports connect app processes on a worker with viewers and browsers on decks. The worker owns declared-port allocation and project listener detection. Each deck owns forwarding listeners and browser proxy state.

Shared port state syncs per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), and port intents use rpc per [../core/03-rpc.md](../core/03-rpc.md). Every ports capability call, including forwarding worker loopback ports, requires explicit manifest permission declarations once the ports capability lands.

```mermaid
flowchart LR
    manifest["manifest [ports.web]"] --> alloc["worker allocates at create"] --> use["{port.web} in spawn"]; listens["process tree listens"] --> detect["worker detects"] --> state["project listener state"] --> decks["decks"]
    intent["viewer intent"] --> engine["deck listener engine"] --> tunnel["tunnel"] --> loopback["worker loopback"]; browser["browser view"] --> proxy["deck proxy"] --> loopback
```
- PT-1: At creation, the worker allocates one free TCP port fixed for the instance per declared name.
- PT-2: Detection observes project process trees and never proves service readiness.
- PT-3: Forward enablement is per deck.
- PT-4: Deck listeners bind `127.0.0.1` only.
- PT-5: The deck listener engine owns the enabled-forward set.
- PT-6: Deck listener state never reaches the worker.
- PT-7: Browser views use isolated per-view proxying, not persistent app-managed forwards.
- PT-8: Apps never open arbitrary network listeners through this contract.

## Declared instance ports
```toml
[ports.web]
[[spawn]]
name = "server"
argv = ["npm", "run", "dev", "--", "--port", "{port.web}"]
```
- PT-9: The worker stores the allocation in instance metadata for the instance lifetime, including across `latticed` restart.
- PT-10: The allocation is not synchronized app state.
- PT-11: The runner reads a declared port with `ctx.port(name)`.
- PT-12: Spawn templates substitute `{port.<name>}` in `argv` and `env`.

## Detected project listeners
| Field | Meaning |
|---|---|
| `port` | TCP port in LISTEN state |
| `iid` | Owning app instance |
| `process` | Process identity or display label |
- PT-13: The worker listener capability exposes listeners owned by process trees in the bound project.
- PT-14: An instance cannot list listeners of another project.
- PT-15: The list reflects worker state, never deck forwarding state.
- PT-16: The same detected list is visible to every deck.
- PT-17: Apps treat stale-listener failure as recoverable.
- PT-18: Detected listener rows replicate from the worker per the sync spec.

## Browser connectivity
| `Port` form | Meaning | Worker acceptance |
|---|---|---|
| `Named(name)` | Declared port of the viewing instance | The name belongs to that instance |
| `Detected` | Sole listener of the instance process tree | Exactly one detected listener exists |
| `Fwd(port)` | Explicit worker loopback port | The target resolves to worker loopback |
- PT-19: `Detected` fails when the instance has zero or multiple listeners.
- PT-20: `View::browser(port, path)` uses the deck proxy, not a separate forward.
- PT-21: Cookies and storage never cross views, workers, or instances.
- PT-22: Each view receives a random per-view proxy token bound to one principal.
- PT-23: Proxy connections without a valid token are refused.

## Forward lifecycle
| Method | Result |
|---|---|
| `listen(port, local_port)` | Bind the local port and tunnel to worker loopback `port` |
| `unlisten(port)` | Close the listener for `port` |
| `toggle(port)` | Listen with the default local port, or unlisten |
| `open_all()` | Enable every non-conflicting candidate |
| `close_all()` | Disable listeners owned through this interface |

| State | Meaning |
|---|---|
| `live` | The local listener is bound and available |
| `off` | No local listener is active |
| `conflict` | The requested local port is unavailable, so the forward is inactive |
- PT-24: Forward lifecycle methods are deck-local host calls to the listener engine, never worker rpc.
- PT-25: The local port defaults to the remote worker port.
- PT-26: An explicit local port remaps the forward.
- PT-27: Each row exposes `port`, `enabled`, `state`, and `connections`.
- PT-28: Detected listeners are candidates, while pins, remaps, ordering, and display metadata are app data.
- PT-29: Apps must not duplicate the enabled-forward set in `app-state`.
- PT-30: On deck restart, the engine binds its stored enabled set again.

```mermaid
sequenceDiagram
    client->>deck: connect
    deck->>worker: open one byte tunnel
    worker-->>deck: bytes
    deck-->>client: bytes
```
- PT-31: One accepted local connection produces one tunneled byte connection.
- PT-32: All tunnel and proxy targets resolve only to worker loopback and require manifest-declared `ports` capability permissions once landed.

## Platform availability
| Platform | Browser forwarding |
|---|---|
| macOS 14+ | Available |
| iOS 17+ | Available |
| iOS 15–16 | In-app browser forwarding unavailable |
- PT-33: On iOS, listeners are foreground-only.
- PT-34: When the deck returns to the foreground, listeners bind again.
- PT-35: Detection alone never creates or enables a forward.
- PT-36: Project listener detection is unavailable to an instance without a project binding.
- PT-37: A worker-mode instance may use its declared ports and browser `Port` forms for its own process tree.

## Open questions
- TBD: What are the port-name charset, length limit, and maximum count?
- TBD: Does allocation reserve the port, and what happens when none is free or another process binds it?
- TBD: Can viewers read numeric declared ports for non-browser UI?
- TBD: What stream path and typed schema carry detected listener rows?
- TBD: What exact type identifies `process`, and how are fork or exec cases attributed?
- TBD: How are host, address family, IPv4, IPv6, and UDP represented?
- TBD: What row fields distinguish enablement, `local_port`, and exact connection counts?
- TBD: What are the engine host-store schema, migration contract, and `close_all` scope?
- TBD: How are proxy tokens generated, rotated, invalidated, and refusal presented?
- TBD: Which API opens a forwarded URL in an external browser?
- TBD: What does product UI show on iOS 15–16, and is a hidden desktop fallback needed?
- TBD: How many concurrent listeners and connections may one app create?
- TBD: How does reverse forwarding from worker to a deck service work?
- TBD: What happens to an enabled forward when its worker listener exits?
