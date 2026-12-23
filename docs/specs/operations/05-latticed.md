# Worker daemon

Status: draft
Owns: the `latticed run` command line, worker serving behavior, the worker data dir layout, and daemon exit behavior.
Composes [../core/07-pairing-config.md](../core/07-pairing-config.md), [../core/03-rpc.md](../core/03-rpc.md), and [../core/04-sync-resume.md](../core/04-sync-resume.md); it does not redefine their contracts.

Abstract: `latticed` is the worker daemon of [../core/06-system-model.md](../core/06-system-model.md). `latticed run` loads the worker config once, connects to the process daemon, binds one UDP socket, registers with the configured relay, and serves every pinned deck. This spec owns its command line, inbound serving, data dir layout, and exit behavior. App, project, package, and process semantics stay in the app SDK specs.

```mermaid
sequenceDiagram
    participant D as deck
    participant R as lattice-relay
    participant W as latticed
    W->>W: load config.toml snapshot, identity, stores
    W->>R: register per CX-62 when [relay] addr is set
    D->>W: connect via relay or direct
    D->>W: calls and channels
    W->>W: dispatch each to its registered service
```

## Command line

| Command | Effect |
|---|---|
| `latticed [--data-dir <path>] run --bind <socket-addr>` | serves the worker until a stop signal or a fatal failure |
| `latticed --version` | prints `latticed <build version>` per IU-13 and exits zero |
| `latticed --help` | prints usage help and exits zero |

- LD-1: The data dir resolves per PAIR-15 of [../core/07-pairing-config.md](../core/07-pairing-config.md); `--data-dir` takes precedence, defaulting to `$LATTICE_DATA_DIR` then the platform path.
- LD-2: `--bind` is required and follows DCLI-1 and DCLI-4 of [03-dev-cli.md](03-dev-cli.md).
- LD-3: `latticed run` requires an existing valid config whose `[node] role` is `"worker"`.
- LD-4: The relay endpoint comes only from `[relay] addr`, and `latticed` has no `--relay` flag.
- LD-5: `latticed` snapshots its config at start, and only the live changes of PAIR-52 apply while it runs.
- LD-6: Identity creation and corruption follow PAIR-24 and PAIR-25.

## Inbound serving

- LD-7: `latticed` accepts every authenticated inbound connection, and only pinned peers authenticate (SM-10).
- LD-8: Each inbound call and channel is dispatched to its registered service independently of the others.
- LD-9: One failed call, channel, or connection never stops the daemon or other peers' traffic.
- LD-10: A call for a method no service registers resets its stream per RPC-26 of [../core/03-rpc.md](../core/03-rpc.md).
- LD-11: `latticed` never serves the test fixtures of [../core/08-rpc-testkit.md](../core/08-rpc-testkit.md) (RT-1).
- LD-12: `latticed` never dials a deck (SM-25).
- LD-13: `latticed` blocks until a datagram, a command, or a timer deadline is due, and never polls on a fixed tick.
- LD-25: A datagram flood never stops `latticed` from serving commands, timers, or a stop signal.

## Data dir layout

| Entry | Owner | Durability |
|---|---|---|
| `config.toml` | PAIR-13 to PAIR-21, PAIR-36 to PAIR-48 | durable, atomic per PAIR-18 |
| identity key file | PAIR-23 | durable |
| control socket | PAIR-69 | while running |
| `logs/` | [02-logs.md](02-logs.md) | durable, bounded |
| project store | app SDK project records spec | durable, atomic per PAIR-18 |
| workspace store | app SDK workspace store spec | durable, atomic per PAIR-18 |
| instance creation-fact store | app SDK instance recovery spec | durable, atomic per PAIR-18 |
| `packages/` | package cache of the app SDK package provisioning spec | durable |
| `app-state/` | app SDK `app-state` spec | durable per-app and binding directories |
| instance state | app SDK instance recovery spec | memory only in R6; process-using instances journal-rebuilt in R9 |
| sync journals and snapshots | SP-88 of [../core/04-sync-resume.md](../core/04-sync-resume.md) | memory only |
| `run/` runtime dir when `XDG_RUNTIME_DIR` is unset or not absolute | [07-latticed-proc.md](07-latticed-proc.md) | process-daemon socket only |

- LD-14: A `latticed` restart serves every stream under a fresh incarnation, so each deck replica receives a snapshot (SP-64).
- LD-15: Durable stores load before the daemon accepts any connection.
- LD-22: The package cache lives in the data dir entry `packages/`.
- LD-26: Sessions, tabs, and pane placements survive a `latticed` restart through the workspace store of the app SDK workspace store spec.
- LD-27: Instances restart with unchanged instance ids, with the R6 app-state reset unless a process journal recovers them per the app SDK instance recovery spec.
- LD-28: R9 `latticed` connects at startup to the default `latticed-proc` socket of [07-latticed-proc.md](07-latticed-proc.md), sends `Hello`, and fails startup as `latticed.proc` when the socket or handshake is unavailable.
- LD-29: If the process-daemon connection ends while running, `latticed` keeps serving decks and non-process apps, retries reconnecting with bounded backoff, rebuilds runners from surviving journals on reconnect per LD-30, and marks process-using instances `failed` per IDR-27 only when loss is unrecoverable.
- LD-30: An existing daemon survives a `latticed` restart; the restarted daemon lists journals, subscribes from retained offsets, and rebuilds process-using runners per the app SDK process rule PR-59 and instance recovery rule IDR-25.
- LD-31: R9 has no in-place `latticed-proc` upgrade; the services of [08-user-services.md](08-user-services.md) and every other deployment start `latticed-proc serve` before `latticed run`.
- LD-32: A stop signal shuts down `latticed` serving without signalling `latticed-proc`, so worker processes continue per SM-5.

## Startup

| Step | Action | Failure |
|---|---|---|
| 1 | resolve the data dir and load `config.toml` | PAIR class (LD-17) or `latticed.role` |
| 2 | create or open the log of [02-logs.md](02-logs.md) | `latticed.io` (LD-20) |
| 3 | load the project, workspace, and instance stores, resolve the worker project roots, and open the package cache | `latticed.store` or `latticed.roots` |
| 4 | connect to the `latticed-proc` socket and send `Hello` | `latticed.proc` |
| 5 | load or create the identity key (LD-6), bind the socket, and start the node | PAIR class, `latticed.bind`, or `latticed.io` |
| 6 | accept connections | none: failures after start follow LD-9 |

- LD-23: `latticed` runs the startup steps in table order and stops at the first failure.
- LD-24: A config or role failure leaves the data dir unchanged, because no step before step 2 writes.

## Exit behavior

- LD-16: Failures write `<code>: <message>` followed by LF to stderr and exit nonzero, per DCLI-19 of [03-dev-cli.md](03-dev-cli.md).
- LD-17: Startup config and identity failures use the PAIR error classes of [../core/07-pairing.md](../core/07-pairing.md), and a data dir in use is `node.in_use` (PAIR-75).
- LD-18: `SIGINT` or `SIGTERM` closes every connection gracefully, flushes the log, and exits zero.
- LD-19: `latticed` prints nothing to stdout while it runs.
- LD-20: A log directory or log file that cannot be created or opened at start is a `latticed.io` startup failure.
- LD-21: A log write failure after start follows LG-13 of [02-logs.md](02-logs.md) and never stops the daemon.

| Code | Meaning |
|---|---|
| `latticed.usage` | argument grammar or value errors |
| `latticed.role` | the config role is not `"worker"` |
| `latticed.bind` | the bind socket cannot be bound |
| `latticed.store` | a durable store fails to load at start |
| `latticed.roots` | a configured project root fails to resolve to an existing directory at start |
| `latticed.io` | log directory or log file unusable at start, or socket or other fatal I/O failure |
| `latticed.proc` | process daemon socket unreachable or handshake failed at start |

## Open questions

- TBD: should `latticed run` default `--bind` so user services (IU-20) need no flag?
