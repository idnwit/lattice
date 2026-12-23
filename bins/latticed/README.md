# latticed

The worker daemon of `docs/specs/operations/05-latticed.md`. It loads the
worker config once, binds one UDP socket, and serves every pinned deck with
the worker app runtime: packages, instances, `/workspace`, and the project
records. It is a thin composition root over `lattice-node`,
`lattice-app-runtime`, `lattice-package-cache`, and `lattice-log`.

```text
latticed [--data-dir <path>] run --bind <socket-addr>
latticed --version
latticed --help
```

When `--data-dir` is omitted, it defaults to `$LATTICE_DATA_DIR`, then the platform data directory (PAIR-15).

## Startup (LD-23)

| Step | Action | Failure |
|---|---|---|
| 1 | resolve the data dir (PAIR-15), load `config.toml`, require role `worker` | PAIR class, `latticed.role` |
| 2 | open `<data_dir>/logs/latticed.jsonl` | `latticed.io` |
| 3 | load `projects.toml`, `workspace.bin`, and `instances.toml`, resolve the worker project roots, open the package cache at `packages/` | `latticed.store`, `latticed.roots` |
| 4 | connect to the `latticed-proc` socket and send `Hello` (LD-28) | `latticed.proc` |
| 5 | load or create the identity, bind, start the node | PAIR class, `latticed.bind`, `latticed.io` |
| 6 | serve the control socket `node.sock` | `latticed.io` |
| 6 | serve until `SIGINT` or `SIGTERM` | exit zero after the log flush |

The relay comes only from the optional `[relay] addr` (LD-4, PAIR-39):
`NodeOptions::configured` runs relay-less when it is absent. Every failure
is one `<code>: <message>` line on stderr and a nonzero exit (LD-16);
nothing reaches stdout while serving (LD-19). The demo app state schema
(DEMO-20) and the terminal app state schema are registered.

## One process per data dir

Between steps 2 and 3 `latticed` takes the lock `node.lock` of the data dir, so a second process fails as `node.in_use` (PAIR-75). After the node starts it serves the owner-only socket `node.sock`, which answers `invite`: `lattice pair` on this machine gets a one-time payload and waits, and the deck that proves its secret is pinned without a restart (`docs/specs/core/07-pairing-invite.md`). A data dir too long for a socket address is reached through `/proc/self/fd` on Linux and is `latticed.io` elsewhere.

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
incarnations each start (LD-14, SP-123), so every deck replica takes a
snapshot: `/projects` and `/workspace` serve their durable stores, and
`/instances` restores every stored live pane-mode instance with its
unchanged `iid`. Process-using instances with a surviving daemon journal
rebuild their runners from that journal through `init` replay and retained
events (PR-55 to PR-67, WH-58 to WH-60); other instances keep the R6 initial
state reset (IDR-1 to IDR-7). A process-daemon loss marks every process-using
instance `failed` and never auto-respawns (LD-29).

## Worker roots

Project creation is confined to the worker roots of
`docs/specs/app_sdk/04-fs-roots.md`: the canonical home directory plus the
canonical `[worker] project_roots` entries, where an entry that does not
resolve to an existing directory stops the start as `latticed.roots`
(FSR-3). The data directory and `~/.ssh` stay denied inside every root
(FS-28); containment compares canonical paths, so a symlink escaping a
root resolves outside it and is denied (FS-29).

## Known limits

- A runtime pump compiles new runners, does cache I/O, and writes the
  project, workspace, and instance creation-fact stores on the owner
  thread, so it briefly delays the connection tasks. The store writes are
  small bounded files in the PAIR-18 atomic pattern. Project folder checks
  run on the blocking pool, bounded by `PRJ_FOLDER_CHECK_TIMEOUT` (2 s,
  PJR-13), so a hung folder holds only its own call.

## Tests

`tests/cli.rs` runs the binary for the command line, each startup failure
class (the project, workspace, and instance stores, and a missing process
daemon included), and clean signal stops. Test daemons provide a fake local
process server answering `Hello` and `List`. `tests/serve.rs` pairs a deck-role `lattice-node` through
the config writers and, over real loopback UDP, provisions the sample,
creates a session and a pane instance in a stored project, follows
`/projects` and `/instances`, restarts the daemon, sees both streams reset
and the pane instance restart with its unchanged `iid`; an unpinned peer is
refused.

`tests/invite.rs` runs `lattice pair` against a real `latticed`, over loopback
and through a real `lattice-relay`, with a deck-role node that pastes the
payload. It uses the `lattice` and `lattice-relay` programs beside `latticed`,
so build or test the whole workspace.
