# 16 — Tunnels

Status: draft
Owns: the tunnel model (target × listener), the tunnel wire, principals and what each may open, stream priority and budget, backpressure, port detection, the deck listener engine internals.
App-facing contracts: [../caps/ports.md](../caps/ports.md), [../caps/deck-ports.md](../caps/deck-ports.md). `DeckProxy` and iOS: [19-deck-proxy.md](19-deck-proxy.md). Embedded SSH and ingress: [17-ssh-ingress.md](17-ssh-ingress.md). User-visible behavior: [specs/04-ports.md](../specs/04-ports.md), [specs/08-ide-access.md](../specs/08-ide-access.md). Decisions: D60, D61, D63.

## Summary

A **tunnel** carries TCP-like byte connections from a **listener** to a **target** on a worker.
Each accepted connection is one QUIC bi-stream. Port forwards, the app browser, IDE access over SSH, and public ingress are all tunnels.
The core (stream, target, splice, lifecycle) never changes; a new listener kind is one trait impl.
Apps never create forwards themselves. The ports panel is an ordinary app on capabilities.

## Model

| Target (on the worker) | Meaning |
|---|---|
| `Tcp{host, port}` | A TCP service on worker loopback (`127.0.0.1` or `::1`) |
| `Unix{path}` | A Unix socket on the worker. TBD: which principal may open one? |
| `Internal{ssh}` | The SSH server inside `latticed` (17-ssh-ingress.md) |

| Listener | Runs on | Accepts |
|---|---|---|
| `DeckTcp{port}` | deck | TCP on `127.0.0.1:<port>` only, never `0.0.0.0` |
| `DeckStdio` | deck | One connection over stdin and stdout: the ssh `ProxyCommand` |
| `DeckProxy` | deck | HTTP `CONNECT` on loopback, for the app browser (19-deck-proxy.md) |
| `Ingress{port}` | ingress node | Public TCP on an allocated port (17-ssh-ingress.md › Ingress) |

## Principals

Which principal a connection may stamp: [18-capabilities.md](18-capabilities.md) › Principals (single owner). This table says what each may open.

| Principal | Kind | May open |
|---|---|---|
| Instance `iid` | instance | With `dev.lattice.deck.ports` `forward`: any loopback port of the worker. Without it: its declared ports and its process tree's listeners, through `DeckProxy` (19-deck-proxy.md) |
| Device, user-initiated | device | Any worker loopback port, for a forward or a browser pane the user opened on that deck (terminal URL hover, `+` Browser). A browser pane's `DeckProxy` token binds to the device principal |
| Device with the SSH grant | device | `Internal{ssh}` |
| Device with the ingress role | device | `Tcp` loopback ports the user exposed to that ingress only (17-ssh-ingress.md › Ingress) |

1. `forward` is worker-wide: any loopback port of the worker, not only the project's. The install diff shows "forward any loopback port of the worker". TBD: narrow it to detected listeners and pins later?
2. The SSH grant guards against apps, not against a paired deck: a paired deck can already open a terminal (17-ssh-ingress.md › SSH grant).
3. An ingress never holds deck powers: no `iid`, no SSH, no capabilities, no streams.
4. Anything else resets the stream before a byte reaches a target.

## Wire

1. Each accepted connection opens one QUIC bi-stream from the listener side to the worker.
2. The first frame is `TunnelOpen{prj, target, principal, conn}` (proposed): postcard, length-prefixed (D19). Raw bytes follow, both ways.
3. Half-close is a stream `finish`. An error is a stream `reset`.
4. The worker checks the principal (Principals), then dials the target. A refused or failed dial resets the stream. TBD: reset error codes?

## Priority

1. Control and state streams run at high priority. Tunnel and fs byte streams run at low priority (quinn-proto stream priority).
2. TBD: exact priority values?
3. Invariant: terminal echo latency stays bounded during a bulk transfer on the same connection. TBD: the bound?

## Stream budget

1. At most 1024 concurrent bidi streams per QUIC connection (proposed).
2. Tunnel and fs byte streams share at most 768 of them (proposed). 256 stay reserved for control, stream data, and input.
3. A tunnel or fs stream over its share is reset at once with a refusal code. TBD: the code?
4. The deck listener engine closes the accepted TCP connection that got the refusal.

## Backpressure

1. quinn-proto has one `stream_receive_window` for every stream of a connection. Tunnel streams get no window of their own.
2. Backpressure happens at the splice: one bounded buffer per connection and direction. A full buffer stops reading the socket. TBD: buffer size?
3. An idle forward costs one listening socket on the deck and nothing on the worker.

## Port detection

Host side of `dev.lattice.ports` (../caps/ports.md).

1. Per project, the worker publishes `prj/<prj>/ports`: a `State` stream of `{port, iid, process}`.
2. It scans sockets in `LISTEN` state owned by the process trees of the project's instances.
3. Linux: `/proc/net/tcp` and `/proc/net/tcp6`, matched to processes through `/proc/<pid>/fd`. macOS: `libproc`.
4. TBD: scan interval, or a trigger (process spawn, output)? UDP listeners?

## Deck listener engine

Host side of `dev.lattice.deck.ports` (../caps/deck-ports.md).

1. It owns every `DeckTcp` listener of the deck: `listen(prj, port, local_port)`, `unlisten`.
2. Per listener it keeps `live | off | conflict` and a connection count. This state is never sent to the worker.
3. It keeps the enabled set per project in its own host store on the deck, not in any app's device KV. The `ports` app reads it through the `dev.lattice.deck.ports` env. On a deck restart the engine binds the enabled set again.

## Examples

Not final syntax.

| App | Manifest | Sketch |
|---|---|---|
| Dev server | `[ports.web]`; spawn `argv = ["npm", "run", "dev", "--", "--port", "{port.web}"]` | Viewer: `View::browser(Port::Named("web"), "/")` |
| Jupyter | `[ports.web]`, `[secrets.token]`; spawn `--port={port.web}`, `env = { JUPYTER_TOKEN = "{secret.token}" }` | Viewer: `View::browser(Port::Named("web"), "/lab?token={secret.token}")`. TBD: how the deck host gets the secret (18-capabilities.md › Host views, rule 3) |
| `ports` | `dev.lattice.ports`, `dev.lattice.deck.ports` (`forward`), `dev.lattice.kv` | Viewer `needs`: `Ports::listeners()`, `DeckPorts::listeners()`. Toggle: `cx.call::<DeckPorts>().toggle(p)`. Pin: `cx.app().pin(p)`; the runner keeps pins in state and worker KV |
| Open in VS Code button | `dev.lattice.deck.ide` | `handle`: on `Press`, `cx.call::<Ide>().open(RelPath::root())` |

## Crates (proposal)

Full proposal, roads, and `deny.toml` wrappers: [18-capabilities.md](18-capabilities.md) › Crates (proposal).

| Crate | Kind | Holds | Must not reach |
|---|---|---|---|
| `net/tunnel` | contract | `Target`, `Listener` trait, `TunnelOpen`, principal checks (sans-IO) | tokio, sockets |
| `worker/tunnel` | adapter | Target dialers, splice. The scanner is `caps/ports/worker` | NSH, wasmtime |
| `deck/tunnel` | adapter | `DeckTcp`, `DeckStdio`, `DeckProxy`. The engine is `caps/ports/deck` | `russh` |
| `net/ingress` | bin | The ingress node, `Ingress` listener | `lattice-fs`, wasmtime, NSH, app state |

1. `Listener` is a trait at a real I/O boundary (.rules/architecture.md rule 5).

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. A `DeckTcp` listener binds only `127.0.0.1`. Check: test `a_deck_tcp_listener_binds_loopback_only`.
2. Bytes arrive in order and complete; a `finish` half-closes one direction only. Check: proptest `a_tunnel_splice_preserves_bytes_and_half_close`.
3. Each principal opens only its row of Principals. Check: test `each_principal_opens_only_its_targets` (instance, user device, SSH device, ingress device).
4. An ingress never opens `Internal{ssh}` or an unconfirmed port. Check: test `an_ingress_cannot_open_ssh_or_unconfirmed_ports`.
5. A tunnel or fs stream over its share is refused; control and input still open. Check: test `the_stream_budget_keeps_control_streams`.
6. Terminal echo latency stays under TBD during a bulk tunnel transfer. Check: two-`Node` harness test `terminal_echo_stays_bounded_during_a_bulk_transfer`.
