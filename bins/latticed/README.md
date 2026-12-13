# latticed

The worker daemon of `docs/specs/operations/05-latticed.md`. It loads the
worker config once, binds one UDP socket, and serves every pinned deck with
the worker app runtime: packages, instances, `/workspace`, and the project
records. It is a thin composition root over `lattice-node`,
`lattice-app-runtime`, `lattice-package-cache`, and `lattice-log`.

```text
latticed [--data-dir <path>] run --bind <socket-addr>
latticed --version
```

## Startup (LD-23)

| Step | Action | Failure |
|---|---|---|
| 1 | resolve the data dir (PAIR-15), load `config.toml`, require role `worker` | PAIR class, `latticed.role` |
| 2 | open `<data_dir>/logs/latticed.jsonl` | `latticed.io` |
| 3 | load `projects.toml`, open the package cache at `packages/` | `latticed.store` |
| 4 | load or create the identity, bind, start the node | PAIR class, `latticed.bind`, `latticed.io` |
| 5 | serve until `SIGINT` or `SIGTERM` | exit zero after the log flush |

The relay comes only from the optional `[relay] addr` (LD-4, PAIR-39):
`NodeOptions::configured` runs relay-less when it is absent. Every failure
is one `<code>: <message>` line on stderr and a nonzero exit (LD-16);
nothing reaches stdout while serving (LD-19). The demo app's state schema
is registered (DEMO-20).

## Serving

One owner loop on a current-thread tokio executor holds the
`WorkerRuntime` and blocks on a stop signal, the next pinned connection,
the next sync channel, or runtime work (LD-13). Each connection gets its
own `MethodRouter` from `WorkerRuntime::register`, and a task per
connection dispatches each call on its own task (LD-8); unknown methods,
the test fixtures included, reset (LD-10, LD-11). Sync channels go to the
owner over a bounded queue for `accept_sync`. The worker's `pkg.get` runs
over the latest connection of the deck that offered the package. A failed
call, channel, or pump is logged and never stops the daemon (LD-9).

On a stop signal the executor drops every connection task, the node closes
QUIC gracefully and joins its owner thread, and the log guard flushes
(LD-18). `/instances`, `/workspace`, and `/projects` draw fresh
incarnations each start (LD-14, SP-123); `/workspace` stays memory-only
until its durability question is decided.

## Known limits

- The node owner loop still wakes on a 10 ms idle tick (`lattice-node`),
  so LD-13 holds for this loop but not yet for the transport below it.
- A runtime pump compiles new runners and does cache I/O on the owner
  thread, so it briefly delays the connection tasks. Project folder checks
  run on the blocking pool, bounded by `PRJ_FOLDER_CHECK_TIMEOUT` (2 s,
  PJR-13), so a hung folder holds only its own call.
- `project.create` denies every folder until the FS-10 worker roots are
  decided (PJ-31).

## Tests

`tests/cli.rs` runs the binary for the command line, each startup failure
class, and clean signal stops. `tests/serve.rs` pairs a deck-role
`lattice-node` through the config writers and, over real loopback UDP,
provisions the sample, creates a session and a pane instance in a stored
project, follows `/projects` and `/instances`, restarts the daemon, and
sees both streams reset; an unpinned peer is refused.
