# 00 — Overview

Status: draft
Owns: product scope, glossary, system components.

## Summary

Lattice is a peer-to-peer terminal. A user pairs **workers** (their machines) and **decks** (control centers: macOS and iOS; web later) into one signed device list.
Decks open **sessions** on workers over an E2E-encrypted, relay-first P2P link.
Coding **agents** run inside sessions and can be watched and steered as raw terminal or as a visual event view.
There is no trusted server. Hosted services (relay, discovery, optional ciphertext store) never see content.
Platform design: [../architecture/README.md](../architecture/README.md).

## Goals

1. Terminal-first workspace across many machines: tabs, splits, panes on different workers.
2. Same model on desktop and mobile. Mobile is thumb-first, not reduced.
3. First-class coding agents: approvals, plans, diffs, from any device.
4. Zero network setup: no open ports, no SSH keys to copy, port forwarding per session.

## Non-goals (v0.1)

- TBD: team / shared workers? Current designs show a single personal account (`/ personal`).
- TBD: hosted (cloud-run) workers?

## System components

| Component | Runs on | Role |
|---|---|---|
| `latticed-proc` | Worker | Frozen process daemon. Owns PTYs and children, raw output ring. Never restarts |
| `latticed` | Worker | Upgradable connectivity daemon and apps runner. Transport, sync, VT emulation, app instances, hooks, files, SSH endpoint. It runs the worker side of pairing and serves the control socket `worker/latticed.sock` (specs/11) |
| `lattice` CLI | Worker | `lattice pair` (specs/01, CLI) and `lattice config` (specs/10). Talks to the running `latticed`. No deck commands: the deck is GUI-only (D53). TBD: where `lo <file>` and the app/layout dev tools (06-apps.md) live |
| Deck | macOS and iOS (v1), web (later) | Rust core (transport, sync, layouts) + NSH UI. 100% Rust |
| Relay | Public (ours) or self-hosted | UDP forwarder: registration, first path, hole-punch coordination, fallback. Each node picks its home relay. Sees ciphertext only |
| Ciphertext store | Later, optional | Mailbox/backup for device sync while peers are offline |

```
deck ══QUIC/E2E (relay → direct)══▶ latticed ──unix socket──▶ latticed-proc
   ▲                                     (worker)
   └══ deck ⇄ deck: user Doc sync (P2P, E2E) ══▶ other decks
```

Details: [architecture/04-worker.md](../architecture/04-worker.md), [05-deck.md](../architecture/05-deck.md), [08-infrastructure.md](../architecture/08-infrastructure.md).

## Glossary

| Term | Definition |
|---|---|
| Node | Any worker or deck. Identified by an ed25519 key (NodeId) |
| Device list | Signed hash chain of the user's nodes. The only authority ("account") |
| Deck | The user's control center: a node that shows and steers workers (macOS, iOS). Not "terminal": that word means a PTY view |
| Worker | A machine running `latticed` + `latticed-proc`, in the device list. Named (`build-01`) |
| Active worker | The worker whose tree a deck shows. Picked on the rail; on start, the most recently paired one (specs/01 › UI). Device-local: each deck keeps its own choice. A switch changes only which tree shows: every connected worker stays subscribed, nothing reloads (proposed) |
| Worker → tab order | One hierarchy per worker: worker → workspace → session → tab → slot (proposed). Each worker keeps its own tree, in `worker/workspaces`. A layout never spans workers. A switch of the active worker hides a tree, never drops it (specs/01 › UI rule 13). A workspace is a list of sessions and stands for one folder on the worker (proposed, specs/03 › Remote view). |
| Stream | Ordered, signed log of changes plus snapshots. Kinds: Log, State, Series, Doc |
| Log file | One rotating file per source (`app`, `worker`, `proc`) in the data dir under `logs/`. See [12-logs.md](12-logs.md) |
| Action | A request from a reader to a stream owner. Effects return as changes |
| App | One Rust crate that builds into a runner (worker) and a viewer (deck). Default app of a new pane: `terminal` |
| Package | Built app: manifest, runner, viewer. Identified by its blake3 hash. Immutable |
| App instance | One running use of an app on one worker, created by a deck. Id `iid`. Isolated from other instances |
| Runner | Worker-side part of an app. Takes actions, drives its processes, reduces their output into state |
| Viewer | Deck-side part of an app. Renders the instance state as a view tree and sends actions |
| Params | Typed input to create an instance (e.g. `cwd`). Validated against the manifest |
| Delta | Encoded changes of one committed reducer call. Decks apply deltas in version order |
| Boot epoch | First version of every `State` stream a worker serves in one `latticed` run: `unix_ms << 20` at its start. Versions after a restart exceed all earlier ones |
| Journal | Per-instance history in `latticed-proc`: meta plus process output and exits. The only source for restore |
| Clean point | Journal offset where older output no longer affects state. The runner trims there |
| Layout | Data tree that places app widgets on screen |
| Link | The P2P connection deck ⇄ worker. Type `direct` or `relay`, with RTT. States: connecting, up, stalled, lost |
| Stalled | Link state: the QUIC connection lives, but no path answered 2 peer pings in a row. Input waits on the connection (specs/02, FR7, FR8) |
| Peer ping | `PEER_PING`/`PEER_PONG` between two peers, every 1 s on every path, outside QUIC. Gives each path's liveness and RTT, and the peer's health (D58; architecture/13-path-control.md) |
| Path | One way to a peer: relay (through `SEND`/`RECV`) or direct (raw UDP: a direct connection, or a punched path). Alive from its first `PEER_PONG`, dead after 2 missed pings. `select` picks the current one (D58) |
| Candidate | An address where a peer may be reached directly: a relay-observed address or a LAN address. Peers swap them in `CANDIDATES`, signed by the node key, through the relay (D63) |
| Punch round | 5 s of `PEER_PING`s every 100 ms to a peer's candidates, which opens both NATs. Only signed candidates are punched (D63) |
| NetCore | The sans-IO connection core of a node: relay registrations, peer routes, peer pings and path selection. Events in, actions out (D55, D58; architecture/10-netcore.md) |
| Suspect round | A relay registration re-registering at once after a network change, a wake, a send failure, a dead relay path, or a new observed address, until its `REG_OK`. Its `RelayClient` retries after 1, 2, 4, then every 5 s (D55, D58) |
| TTR | Time to recover: from a working network on the deck until input reaches the worker and a screen update reaches the deck (specs/02 › Fast recovery) |
| Remote view | What a deck is (proposed): it shows the worker's shared UI state (`worker/workspaces`) and changes it only by actions. A change shows only after the worker confirms it. The deck keeps every connected worker's stream and every tab's viewer live. It holds only device-local state: focused pane, scroll, window size, active worker. It cannot edit offline (architecture/02-sync.md › Shared UI state) |
| Session | Named, persistent workspace on one worker (`api-server`). Holds tabs, port forwards, agents |
| Tab | Ordered child of a session. Holds a split tree of panes |
| Pane | One leaf in a tab. Shows the viewer of one app instance: shell, agent, browser, or file viewer. Id `tab.pane` (`1.2`) |
| Reattach | On link-up, the deck opens a tab for each instance in `worker/apps` that no pane shows (specs/03 › Reattach) |
| Agent | A `coding_agent` app instance (claude-code, codex, …), opened from the deck UI. Its process runs in a PTY |
| Hook event | Structured event emitted by an agent (PreToolUse, PostToolUse, TodoWrite, Notification…) |
| Approval | An agent request that waits for the user: Allow / Always / Deny |
| View | How an agent pane renders: TTY, Visual, Zoom, Mirrored |
| Port forward | Mapping `worker:remote → deck localhost:local`, owned by a session |
| Extension | User-facing name for a `files`-kind app that opens file types or links |
| Connect info | One-time pairing offer from `lattice pair` on a worker: the worker's contact (which names its NodeId), a `pair-id` (UUID) and a random one-time pair-key. The worker expires it after `PAIR_TTL` (D66). Pasted into the deck. See specs/01 |
| Allowlist | The decks a worker serves (`worker/decks`). M1 stand-in for the device list |
| Home relay | The relay a node registers at and keeps alive, set as `udp://host:port`, or `none` for direct only (D49) |
| Public address | A node's contact once registered at its home relay: `udp://<node id>@<relay host>:<relay port>` (D54). Shown as `relay.example.com:7400 · 7f3a…c91e` |
| Dial rule | How a dialer reaches a contact's `host:port`. Until D64: a race of a relay probe and a direct QUIC Initial (specs/02 rule 19a; D54). From D64: the link sends a relay leg and an `INIT` in one flight, then runs the link handshake, relay first (architecture/16-link-handshake.md › Dial flow) |
| Link handshake | Noise_IK, framed as WireGuard's (`INIT`, `RESP`, `COOKIE_REPLY` under load): proves both NodeIds before any QUIC packet; `accept` yields a verified NodeId. Link control then travels in session records (D64; architecture/16-link-handshake.md) |
| Relay probe | A `REGISTER` with all-zero node id, signature and cookie. A relay answers it with a `COOKIE`; it names no node (01-transport.md, Relay rule 29) |
| Contact | How peers reach a node: the address `udp://<node id>@<host>:<port>`. `host:port` is its home relay (its public address) or, with relay `none`, the node itself. No relay id inside (D54; specs/01 › Contact) |
| Settings registry | The set of setting schemas: platform keys `lattice.*` plus each app's `app.toml` `[settings]`. Only registered keys apply (D51) |
| Scope | Where a setting value lives: `device` (This deck), `user` (synced Doc), `default` (schema), or `worker` (the worker's `config.toml`) |
| Release channel | A rolling GitHub release `install.sh` installs from: `stable` (the newest release of each binary) or `dev` (a build of `main`). Lists `versions.txt` (D62; specs/10 › Install) |
| Build version | A binary's version as its `--version` prints it: `X.Y.Z+<sha>` for a CI build (12 hex digits of the commit), `X.Y.Z` otherwise (D62) |

## Spec index

| # | Spec |
|---|---|
| 01 | [Pairing and identity](01-pairing.md) |
| 02 | [Connectivity and sync](02-connectivity.md) |
| 03 | [Sessions, tabs, panes](03-sessions.md) |
| 04 | [Port forwarding](04-ports.md) |
| 05 | [Agents](05-agents.md) |
| 06 | [Files and extensions](06-files-extensions.md) |
| 07 | [Media input](07-media-input.md) |
| 08 | [IDE access](08-ide-access.md) |
| 09 | [Keyboard](09-keyboard.md) |
| 10 | [Settings](10-settings.md) |
| 11 | [Worker control socket](11-control-socket.md) |
| 12 | [Logs](12-logs.md) |
