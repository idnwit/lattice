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
4. Zero network setup: no open ports, no SSH keys to copy, port forwarding per project.

## Non-goals (v0.1)

- TBD: team / shared workers? Current designs show a single personal account (`/ personal`).
- TBD: hosted (cloud-run) workers?

## System components

| Component | Runs on | Role |
|---|---|---|
| `latticed-proc` | Worker | Frozen process daemon. Owns PTYs and children, raw output ring. Never restarts |
| `latticed` | Worker | Upgradable connectivity daemon and apps runner. Transport, sync, VT emulation, app instances, hooks, file service, tunnels, embedded SSH server. It runs the worker side of pairing and serves the control socket `worker/latticed.sock` (specs/11) |
| `lattice` CLI | Worker | `lattice add-deck` (specs/01, CLI) and `lattice config` (specs/10). Talks to the running `latticed`. No deck commands: the deck is GUI-only (D53). TBD: where `lo <file>` and the app/layout dev tools (06-apps.md) live |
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
| Stream | Ordered, signed log of changes plus snapshots. Kinds: Log, State, Series, Doc |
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
| Path | One way to a peer: relay (through `SEND`/`RECV`) or direct (raw UDP: a direct connection; punching lands in M2.5). Alive from its first `PEER_PONG`, dead after 2 missed pings. `select` picks the current one (D58) |
| NetCore | The sans-IO connection core of a node: relay registrations, peer routes, peer pings and path selection. Events in, actions out (D55, D58; architecture/10-netcore.md) |
| Suspect round | A relay registration re-registering at once after a network change, a wake, a send failure, or a dead relay path, until its `REG_OK` (D55, D58) |
| TTR | Time to recover: from a working network on the deck until input reaches the worker and a screen update reaches the deck (specs/02 › Fast recovery) |
| Project | Named root folder on one worker (`lattice` → `/home/ada/src/lattice`), id `prj`. Holds sessions, the port list, one `files` instance (specs/12) |
| Project root | The canonical absolute path of a project. Must lie under `projects.allowed_roots`. Bound to each instance at `create` as `{project}` |
| Session | Named, persistent set of tabs inside one project (`api-server`). Holds tabs and agents |
| Tab | Ordered child of a session. Holds a split tree of panes |
| Pane | One leaf in a tab. Shows the viewer of one app instance: shell, agent, browser, or file viewer. Id `tab.pane` (`1.2`) |
| Agent | A `coding_agent` app instance (claude-code, codex, …), opened from the deck UI. Its process runs in a PTY |
| Hook event | Structured event emitted by an agent (PreToolUse, PostToolUse, TodoWrite, Notification…) |
| Approval | An agent request that waits for the user: Allow / Always / Deny |
| View | How an agent pane renders: TTY, Visual, Zoom, Mirrored |
| Port forward | Mapping `worker:remote → deck localhost:local`. The port list belongs to a project; enabled or not is per deck. A tunnel with a `DeckTcp` listener |
| Tunnel | Byte connections from a listener to a target on a worker; one QUIC bi-stream per connection (architecture/16-tunnel.md) |
| Target | Tunnel end on the worker: `Tcp{host, port}`, `Unix{path}`, or `Internal{ssh}` |
| Listener | Tunnel end that accepts connections: `DeckTcp`, `DeckStdio`, `DeckProxy`, or `Ingress` |
| Ingress | Node role in the device list: a paired peer that accepts public TCP and splices it to user-confirmed loopback ports. Plain passthrough, no TLS (architecture/17-ssh-ingress.md) |
| Principal | Who a capability call, need, or tunnel acts for, stamped by the host. Kinds: instance (`iid`) and device (NodeId). An ingress is a device with the ingress role (architecture/16-tunnel.md › Principals) |
| `RelPath` | A validated path relative to the project root. The only path form apps see |
| Etag | File version key; mutable files are keyed by `(path, etag)`. Fields: [architecture/14-fs.md](../architecture/14-fs.md) › Contract |
| Watch stream | `State` stream of one watched path: `prj/<prj>/dir/<id>` (entries of a directory) or `prj/<prj>/file/<id>` (one file's entry) (architecture/15-fs-watch.md) |
| `FileRef` | A file a view names for a host view; the deck host fetches the bytes. `FileRef::latest(p)` follows the etag |
| Capability | A versioned, typed interface to a platform service, id `dev.lattice.<name>` or `dev.lattice.deck.<name>`. The unit of extension (architecture/18-capabilities.md; docs/caps/) |
| CapHost | The host impl of a capability on the worker or the deck. Checks scopes for each principal |
| Cx | The viewer's outbound handle: `cx.app()` calls runner reducers, `cx.call::<C>()` calls a capability |
| Ctx | The runner's effect recorder: process effects, `ctx.call::<C>()`, `ctx.port(name)` |
| Needs | What capability data an app part declares it needs (`n.add(Fs::dir(p))`). The host diffs and subscribes |
| Env | The capability data the host delivers for `Needs`. Each value is a `Got`: `Loading`, `Ready`, or `Failed(CapError)` |
| Host view | A host widget for bytes that never enter WASM: `View::image`, `View::media`, `View::web_file`, `View::browser` |
| Worker KV | Durable key-value data of an app, per app and project, on the worker (`dev.lattice.kv`) |
| Device KV | Key-value data of an app on one deck, never sent to the worker (`dev.lattice.deck.kv`) |
| Viewer-only app | An app with `runner = "none"`: no worker `Store`; it still has an `iid` and a process-less journal |
| Listener engine | The deck part that binds `DeckTcp` listeners and keeps their per-deck state and enabled set (`dev.lattice.deck.ports`) |
| DeckProxy | The deck's loopback HTTP `CONNECT` proxy for the app browser. One token per browser view binds it to an `iid` |
| SSH grant | A per-device permission, stored on the worker, to open the worker's SSH server through the tunnel (specs/08) |
| Port list | The detected listeners of a project (worker) plus the `ports` app's saved pins and remaps |
| `prj` | Id of a project. Not `pid`, which means a process id |
| `projects.allowed_roots` | Worker config key: directories a project root must lie under (specs/10) |
| Extension | User-facing name for a `files`-kind app that opens file types or links |
| Invite | One-time pairing offer from the deck GUI: deck contact (which names the deck NodeId), secret. The deck expires it after 5 minutes. Given to `lattice add-deck` on stdin (D47, D53) |
| Allowlist | The decks a worker serves (`worker/decks`). M1 stand-in for the device list |
| Home relay | The relay a node registers at and keeps alive, set as `udp://host:port`, or `none` for direct only (D49) |
| Relay id | The relay's ed25519 public key. Signed into `REGISTER`; pinned on first contact (D50) |
| Public address | A node's contact once registered at its home relay: `udp://<node id>@<relay host>:<relay port>` (D54). Shown as `relay.example.com:7400 · 7f3a…c91e` |
| Dial rule | How a dialer tells a relay from the node at a contact's `host:port`: it races a relay probe against a direct QUIC Initial (specs/02 rule 19a; D54) |
| Relay probe | A `REGISTER` with all-zero node id, signature and cookie. A relay answers it with a `COOKIE`; it names no node (01-transport.md, Relay rule 29) |
| Contact | How peers reach a node: the address `udp://<node id>@<host>:<port>`. `host:port` is its home relay (its public address) or, with relay `none`, the node itself. No relay id inside (D54; specs/01 › Contact) |
| Settings registry | The set of setting schemas: platform keys `lattice.*` plus each app's `app.toml` `[settings]`. Only registered keys apply (D51) |
| Scope | Where a setting value lives: `device` (This deck), `user` (synced Doc), `default` (schema), or `worker` (the worker's `config.toml`) |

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
| 12 | [Projects](12-projects.md) |
