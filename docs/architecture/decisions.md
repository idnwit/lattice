# Decisions

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win.
Exception: D67 (GPUI deck renderer, 2026-12-13) is a current owner decision for the greenfield deck.

Status per entry: `proposed` (needs owner OK) · `accepted` (owner agreed) · `rejected`.
Research date: 2026-11. Re-check versions before implementation.

## Log

| # | Decision | Status | Why | Ref |
|---|---|---|---|---|
| D1 | Two node types: worker and **deck** (control center). No trusted server, no account server | accepted | E2E by construction | README |
| D2 | L1 = our own UDP transport: relay first, then hole punch. Relay is a thin UDP forwarder | accepted | iroh relay path is TCP; we want UDP end to end and full control | 01 |
| D3 | L2 = upstream `quinn` over our own `AsyncUdpSocket` ("magic socket" picks relay or direct under one virtual address). `noq` multipath is the later upgrade | accepted; driver amended by D56 (quinn-proto in an owner loop); path choice under it by D58 | Mature upstream; terminal traffic tolerates switch hiccups; trait keeps the swap cheap | 01 |
| D4 | One QUIC connection per peer pair; one stream per process | proposed | No cross-session head-of-line blocking | 01 |
| D5 | Terminal output v1 = reliable stream; datagram screen-state mode later | proposed | Simple first | 01, 02 |
| D6 | Platforms: worker macOS + Linux; deck macOS and iOS in v1 (iOS sideloaded), web later; no Windows | accepted; amended by D67 (deck adds Linux desktop) | Native first removes WebTransport, JS trust, Safari limits. iOS shares the whole deck core; only views differ | 05 |
| D7 | 100% Rust. Deck UI on NSH (pure-Rust mode, native views) | accepted; NSH part superseded by D67 (GPUI); 100% Rust stays | Owner choice; one language | 05 |
| D8 | One sync model: per-writer signed log + snapshot; kinds Log / State / Series / Doc | proposed | Covers terminal, events, metrics, config | 02 |
| D9 | Loro CRDT for multi-writer Doc | proposed | Rust + movable tree, stable 1.x | 02 |
| D10 | Identity = signed device list + shared content key (HPKE-sealed). No MLS in v1 | proposed | Single user, < 10 devices | 03 |
| D11 | Worker = `latticed-proc` (frozen) + `latticed` (upgradable) | accepted | Upgrade never kills processes | 04 |
| D12 | VT emulator in `latticed`, not `latticed-proc` | proposed | Emulator fixes must not restart the frozen daemon | 04 |
| D13 | Apps = WASM (runner + pure viewer emitting our view tree) **from v1**. Built-in features (terminal, coding_agent, files, ports, git, metrics) are WASM apps on the same API. M1 runs a native `terminal` runner behind the same `Runner` trait until M4 | accepted | One extension path; dogfood the API; agents can build apps | 06 |
| D14 | Our own view-tree → NSH interpreter. Do not use NSH TSX plugins | superseded by D67: the view tree goes to a GPUI adapter | NSH plugins are TSX/QuickJS only; conflicts with 100% Rust | 05, 06 |
| D15 | Layouts are data; generators may emit them | proposed | Safe for agent-authored layouts | 07 |
| D16 | Agent-built apps: coding agents follow our docs + `lattice` CLI to build and deploy apps | accepted | Owner intent ("shape it by asking") | 06 |
| D17 | Own status escape sequence (not herdr OSC 7501) | accepted | herdr is reference only | 04 |
| D18 | Hosted = public UDP relay only; rate limits later. Ciphertext store optional, later | accepted | No account server | 08 |
| D19 | Sync payload encoding = postcard, `u32` length-prefixed frames | accepted | 100% Rust; compact; serde. Cross-language not needed | 02 |
| D20 | Layer 1 crate graph per `brickie.toml`: `lattice-key` (base) holds `NodeId`; sync wire messages in `lattice-sync-proto`; NSH lives in `lattice-deck` only (amended by D39) | accepted; NSH part superseded by D67 | Same-row crates cannot share `NodeId`; NSH is I/O with one user | 09 |
| D21 | Toolchain pinned in `rust-toolchain.toml` (1.100.0); MSRV 1.97 | accepted; the NSH reason lapses with D67 (D67 › Consequences) | NSH 0.7 needs rustc ≥ 1.97 | 05 |
| D22 | App = **runner** (worker) + **viewer** (deck). Replaces "worker part / view part" | accepted | Owner naming; the runner is not optional | 06 |
| D23 | Decks create **app instances** with `create{app, package, params}` on `worker/apps`; `close` stops, waits for exit, then deletes. Every process belongs to one instance | accepted | One entry point; apps without processes (metrics) | 06 |
| D24 | No auto-attach by argv or events. An agent typed in a shell stays part of its `terminal` instance | accepted | Agents open from the UI only | 06, specs/features/agent-experience.md |
| D25 | Instances fully isolated: one runner sandbox each, nothing shared between instances. No shared app data | accepted | Fault and data isolation; simplest model | 06 |
| D26 | Restore only from `latticed-proc`: per-instance journal (meta + process output + exits), replay with effects dropped. Actions are never stored; each app decides what survives | accepted | Runner is a reducer over a pure process; `latticed` stays stateless | 04, 06 |
| D27 | Instance model and create API ship in M1 with the `terminal` app | accepted | Platform concept; terminal is the first instance | ROADMAP |
| D28 | `Trim{iid, upto}` lets a runner drop journal history at clean points (terminal: `clear`). No checkpoint | accepted | Keeps history small without app data in `latticed-proc` | 04, 06 |
| D29 | App = one Rust crate built twice (`runner`, `viewer` features) into a package keyed by blake3. A worker without the package pulls it from the deck on `create` | accepted | Both parts share model and API; no registry needed in v1 | 06 |
| D30 | Typed state as in `realtime-workspace` RFC-0005 §6: synced types with draft, commit, rollback, apply; no prediction | accepted | Changes cost O(touched); decks get state then deltas only | 06 |
| D31 | Unit of sync = whole instance state. 1024-delta queue per instance; a reader outside it gets the full state. Scrollback syncs in full until a dedicated type exists | accepted | Simplest model that still sends deltas | 02, 06 |
| D32 | Hook events and agent integration deferred until after the M1 terminal PoC | accepted | Simplest PoC first | 04, ROADMAP |
| D33 | Effects recorded in `Ctx`, run after commit, dropped on replay. Timers via `wake_at` | accepted | Deterministic replay; shell input goes straight to the process | 06 |
| D34 | SDK: synced types and derive copied from `rtf-core` and `rtf-macros` into `lattice-state` and `lattice-state-macros` | accepted | Proven code; encoding-agnostic via serde | 06 |
| D35 | A runner ends its instance with `finish`; `terminal` finishes when its shell exits. `close` sends `SIGHUP` and waits; `kill` sends `SIGKILL` from the tab context menu | accepted | No stuck panes; user stays in control | 06, specs/features/workspaces-sessions.md |
| D36 | Reducers are typed methods of an app-defined interface trait (`#[lattice_app::interface]`): the app chooses params, result, and error. The macro generates the action enum, the runner adapter, and a typed client with tickets, as `realtime-workspace` `#[rtf::interface]` | accepted | Simple, typed end to end; the platform moves opaque bytes | 06 |
| D37 | Hooks (`start`, `on_output`, `on_exit`, `on_gap`, `resumed`, `wake`) stay in the fixed `App` trait; only `on_output`, `on_exit`, `on_gap` replay | accepted | System events are the platform's; actions are the app's | 06 |
| D38 | `Res` of a reducer is a reply to the caller only: not stored, not replayed, never needed to render. App errors cross the wire as `{code, detail}` | accepted | State is the only source of views (as RFC-0005 TA-20) | 02, 06 |
| D39 | NSH lives in `lattice-deck`, the UI library `lattice-deck-ui` (components + desktop and mobile layouts, examples show the wiring), and the `viewer` feature of app crates through `lattice-deck-ui`. Interim until viewers are WASM with a view tree (M4) | accepted; NSH part superseded by D67 | Owner: viewers belong to their app; one component library | 05, 06 |
| D40 | M1 PoC deck = workspace only (tabs, splits, `+` menu with Echo and Terminal). A split opens an app picker, never a default app | accepted | Simplest PoC; platform not biased to the terminal | specs/features/workspaces-sessions.md |
| D41 | Mobile layout shows one region at a time (left panel, workspace, right panel) with a self-hiding switcher; desktop toggles panels beside the workspace | accepted | Owner | specs/features/workspaces-sessions.md, 05 |
| D42 | Runners and viewers are WASM already in the M1 PoC, including `terminal`. Supersedes the native interim of D13/D27 and the native-viewer part of D39. `lattice-deck-ui` stays the component and layout library the deck's view-tree interpreter draws with | accepted; the `lattice-deck-ui` part superseded by D67 (removed in R4) | Owner: one path for every app from the first build | 05, 06 |
| D43 | WASM ABI v0 = core wasm + postcard: a few exports (`alloc`, `free`, `init`, `dispatch`, `hook`, `wake_at`, `snapshot` for runners; `load`, `apply`, `render`, `handle` for viewers), every value a postcard envelope. Component model + WIT later; the envelopes carry the same data | superseded by U4 (../POC-DECISIONS.md): the first runtime uses the component model / WIT, specified in specs/app_sdk/15-wasm-runtime.md | Simplest first; no componentize step; runs on wasmtime (and an interpreter on iOS) | 06 |
| D44 | The worker ships no app. Built-in apps live in `crates/apps/` (one folder per app, marked by its `app.toml`; moved from `apps/` by the zoom-layout refactor), build to packages (`app.toml`, `runner.wasm`, `viewer.wasm`, blake3), and are embedded in the deck. A worker missing a package fetches it from the creating deck over the link (`BlobRequest` → `Blob`) | accepted | Install later works the same way | 04, 06 |
| D45 | `[[spawn]]` argv is fixed by the manifest; `$SHELL` (the worker's login shell, fallback `/bin/sh`) is the only expansion. The runner's `Spawn` effect picks only the cwd (empty: home) and the initial PTY size. The worker host resolves templates; it no longer links per-app spawn code | accepted | Replaces native `SpawnFn` registration, which D44 removed with native apps | 04, 06 |
| D46 | Empty `create` params mean the app's default params (`App::Params: Default`). The deck creates from the `+` menu and the app picker with empty params; it links no app crate and never encodes an app's params | accepted | Deck holds only packages (D44); no params form in v1 (specs/features/workspaces-sessions.md rule 11) | 06 |
| D47 | Pairing runs from the deck: `Add worker` shows `lattice add-deck <invite>`; the user runs it on the worker, which dials the deck (pinning the deck key) and proves the invite secret. The deck learns the worker key from TLS, the worker learns the deck key from the invite. Replaces "the worker prints a code" (specs/core/01-connectivity.md before M1.6) | superseded by D66 | Owner: the deck user is already at the deck; copying one command to a shell is the natural step; mutual keys with no MITM window. Known limit: the worker must reach the deck's `ip:port`; a deck behind NAT or a VPN with no return route cannot pair (specs/core/01-connectivity.md, Network requirements). Lifted for relay-backed decks by D49 | specs/core/01-connectivity.md, ROADMAP |
| D48 | NodeId text form: 64 lowercase hex digits (CLI, files, logs). Invite codes use base32 for the whole payload | accepted | Used in `worker/decks` and `deck/workers` (earlier also `worker.addr`, removed by D53); unambiguous; no new dependency | specs/core/01-connectivity.md, 03 |
| D49 | Every node (deck and worker) has its own home relay (`udp://host:port`, or `none` for direct only). Registered, it gets a public address (`Contact::Relay`: relay `host:port`, relay id), held beside the NodeId. A dialer registers at the target's relay and connects there; a node may hold several registrations | accepted; address form superseded by D54 | Owner. Lets peers on different relays connect (resolves relay federation), and pairing no longer needs a route to the deck's IP. Relays stay independent | 01, 08, specs/core/01-connectivity.md, specs/core/01-connectivity.md |
| D50 | Relay id trust on first use: `COOKIE` appends `relay_id`; the node pins it (worker `config.toml`, deck device setting) and reports `relay.id_changed` after `ID_MISMATCH_LIMIT` mismatches. `udp://<id>@host:port` pins explicitly. A peer's address carries the id, so dialing needs no first contact | accepted; "a peer's address carries the id" superseded by D54 | Owner. Config holds only a URL; the `REGISTER` signature needs the id. Trade-off: first-contact attacker can force a wrong pin (denial of service only; 03) | 01, 03, specs/core/01-connectivity.md |
| D51 | Settings come from a registry of schemas (`lattice.*` plus each app's `[settings]`). Scopes: device > user (synced `user/meta` Doc) > default. Worker settings live in the worker's `config.toml`, edited with `lattice config`, and published as the `worker/config` stream; v1 decks show them read-only. The v1 TOML view is read-only (owner's choice) | accepted | Owner. One model for the editor, mobile, and the TOML view; host-side validation | specs/features/settings.md, 06 |
| D52 | ~~A CLI never registers at a relay with a node key while a process with that key runs. `latticed add-deck` and `lattice invite` send the request over a control socket in the runtime dir (`latticed.sock`, `deck.sock`; postcard frames); the running process dials with its existing registration. With no process running, the CLI registers itself~~ | superseded by D53 | Owner. Two `REGISTER`s of one NodeId at one relay replace each other's binding (01, Relay rule 9) | specs/core/01-connectivity.md, 01 |
| D53 | Single-owner pairing: only the process that holds a node key pairs. Worker: `latticed`; `lattice add-deck` sends one `AddDeck` over `<data dir>/worker/latticed.sock` (same-uid peer check) and reads the code from stdin only. Deck: the GUI only, one in-memory invite; `New invite` replaces it. One round trip `PairRequest{secret, name, contact}` → `PairOk{name}`; a refusal is a transport close; the deck saves before `PairOk`. Invite = `{deck, Contact, secret}`, no expiry in the code (D54: `{contact, secret}`). `lattice` CLI is worker-only (`add-deck`, `config`); `lattice invite`, `latticed add-deck`, `lattice attach`, `lattice probe`, `deck.sock`, the lock files and `worker.addr` are removed. Supersedes D52 | accepted; invite flow superseded by D66 (single owner kept) | Owner. One pairing path per side; one registration per NodeId by construction; fewer messages, states, timers and codes. Cost: a lost `PairOk` leaves a deck entry the worker refuses (availability only) | specs/core/01-connectivity.md, 01, 03 |
| D54 | One address form for every node: `udp://<node id>@<host>:<port>` (`Contact`). `<node id>` is always the node addressed. `host:port` is where to send: the node's home relay, or the node itself (relay `none`). The relay id leaves the address: a dialer pins it on first contact, keyed by relay `host:port` (D50). A relay URL `udp://[<relay id>@]host:port` has the same shape; there the target is the relay. Invite = `{contact, secret}`; `deck/workers` holds addresses. Relay first: a node with a home relay hands out its relay address. The deck reads `lattice.connectivity.relay` and registers there; one deck transport carries invites and links. Dial rule: a `host:port` that is not the own home relay gets a race. A relay probe (`REGISTER` with all-zero node id, signature and cookie) and a direct QUIC Initial go out at once. A `COOKIE` from the probed address means relay; a handshake verified against the node id means direct. No answer is remembered. A probe-learned relay id is kept only once the dial through it opened. The host keeps the pins (worker: in memory for the life of `latticed`; deck: its settings) and passes the one for the contact's `host:port` to each dial; the transport keeps none. Supersedes the address parts of D49, D50 and D53 | accepted; pin keeping amended (relay pins belong to hosts); dial race superseded by D64; invite and deck relay superseded by D66 | Owner. One shape for relay and direct, room for later schemes, no relay id to copy. Lifts the D47 limit for relay-backed decks. The race (owner, after the D54 design review) replaced probe-then-wait: no probe wait on direct dials, no answer cache. Cost: the first dial through a peer's relay is trust on first use (denial of service of that dial only; TLS still pins the node id; 03) | specs/core/01-connectivity.md, specs/core/01-connectivity.md, specs/features/settings.md, 01 |
| D55 | Fast recovery: one sans-IO `NetCore` per node owns every connection decision: relay registrations and peer routes. Events in: `Recv`, `Tick`, `NetworkChanged`, `SendFailed`. Actions out: `Send`, `Status`. A network change or wake re-registers at once. The node's owner loop (D56) runs it, never returns a send error to quinn-proto, and pings connections on a poke. Stable stateless-reset key. The deck `Link` (up, stalled, lost) is the only reconnect supervisor. Numbers proposed. Details below | accepted; stall check and stall probes superseded by D58; `NetCore` placement amended by D64 | Owner. Decks lose the network often; recovery must start at once, and every scenario must be testable as an event sequence | 10, 11, specs/core/01-connectivity.md |
| D57 | Fork `quinn-proto` 0.11.19 under `vendor/quinn-proto` (`[patch.crates-io]`) with one patch: a congestion-blocked 1-RTT space still sends a due ACK, with a PING, outside the window: a deliberate deviation from RFC 9002. Every change is marked `lattice patch`. Drop the fork once upstream sends ACKs while congestion blocked. Details below | superseded by D61 | Owner: fix S11, do not accept PTO-bound recovery. No public quinn-proto API unblocks a busy sender (`path_changed` leaves bytes in flight; the peer cannot ACK packets it never got) | 12, 11, D56 |
| D56 | Ownership, no locks: every piece of mutable state has exactly one owner. Others reach it only by bounded channel and oneshot reply. Locks, atomics, `Cell`, `RefCell` and `OnceLock` are forbidden in our code. Networking: drop the async `quinn` crate; one owner task per node drives `quinn-proto` 0.11.19 directly. Details below | accepted; `Node` holds `LinkCore` (D64) | Owner. No lock order, no lock on a hot path, and a deterministic whole-stack test | 10, .rules/architecture.md |
| D58 | Path control by a 1 s peer ping ([13-path-control.md](13-path-control.md)) (selector parked until M2.5, un-parked by D63): `PEER_PING` `[0x30][t 8]` and `PEER_PONG` `[0x31][t 8]` on every path, outside QUIC, from one node tick. Per path: last 3 RTT samples (min), `missed`, `better`. Dead after 2 missed pings. `healthy` = some path alive or new. Pure `select`: failover when `current` dies, upgrade after 2 better rounds. Supersedes D55's QUIC-traffic stall check and stall probes, and the M2.4 `PathSelector`. Numbers proposed. Details below | accepted | Owner: a good path selected within 1–3 s; latency known while some path is alive; simplest PoC code | 13, 10, 11, 12, specs/core/01-connectivity.md |
| D59 | Reattach: on every link-up, the deck reads the worker's first `worker/apps` state and opens one tab per listed instance that no pane shows, in `iid` (creation) order, titled as from the `+` menu. `closing` instances are skipped; `failed` ones open marked failed. Never a second tab for a shown instance. Existing tab and pane model only | accepted | Owner delegated product decisions overnight. A restarted deck showed none of the shells still running on its worker; persistent instances need a way back in and a way to close | specs/features/workspaces-sessions.md, 09 |
| D60 | `latticed-proc` upgrades in place ([14-proc-state.md](14-proc-state.md)): journals and the process table live in one fixed shared-memory region per journal (`lattice-proc-state`: sans-IO core over `&mut [u8]`, `Storage` trait, `memfd`/`shm_open` impls). On `Upgrade{path}` the daemon checks the new binary (`--check-layout`), clears `FD_CLOEXEC` and `execve`s it: same pid, children and PTYs. Own version; an equal version is never touched. Chunks hot/cold with a `codec` byte; lz4 is phase 2 | proposed; own version amended by D62 | A fix to the frozen daemon never reached a running worker without ending its sessions. Measured on macOS 15.1 and Linux 7.0 | 04, specs/features/settings.md |
| D61 | No quinn-proto fork: crates.io 0.11.19 unpatched (`vendor/` deleted). When a peer comes back (its first `PEER_PONG` after every path was dead), `Node` fires each of its connections' next quinn-proto timer at once, at most twice, and only before the idle timer can be due: the backed-off PTO, whose probes pass the congestion window (RFC 9002, section 6.2.4). Details below | proposed | Owner: drop the fork, keep the code as simple as possible; rare cases become `TODO:`. Conforms to RFC 9002, and recovers S11 and both-busy in about 1.1 s in the harness (FR5: ≤ 2 s) | 12, 11, D57 |
| D62 | Per-crate versions ([14-proc-state.md](14-proc-state.md) › Version, [specs/features/settings.md](../specs/features/settings.md) › Install): every crate has its own `version`, and release-plz bumps it from its commits and its dependencies. Tags `<package>-vX.Y.Z`; a GitHub release for each of the five binaries only. A rolling `stable` release holds the newest release of each binary, `dev` every build of `main`; each lists `versions.txt`. CI builds print `X.Y.Z+<sha>`. `install.sh` downloads only binaries whose version differs. `latticed-proc` is no longer bumped by hand. Supersedes D60's own-version rule. Details below | accepted | Owner. One workspace version re-released every binary for any change, and the frozen daemon needed a hand bump with a CI check | 14, specs/features/settings.md, .rules/engineering.md |
| D63 | Hole punching ([13-path-control.md](13-path-control.md) › Direct paths): peers swap candidates end to end in a peer control message `CANDIDATES` (`0x32`) inside `SEND`/`RECV`, signed by the sender's node key for the receiver, with a `seq` replay guard; `PUNCH_REQ`/`PUNCH_GO` and the punch nonce are dropped, `t` ties a punch `PEER_PONG` to its `PEER_PING`. Candidates: relay-observed and LAN addresses (`if-addrs`). Punch rounds of 5 s at 100 ms after the relay connection is up and on each accepted `REG_OK`; no periodic re-punch, no birthday probing. Unsigned or wrongly signed lists are dropped; the path layer never depends on QUIC. `select` un-parked, rule 21 unchanged. Numbers proposed. Details below | accepted; candidate trust, signature and placement amended by D64 | Owner: the relay only provides the channel between peers, so later extensions need only peers and relay. Unauthenticated candidates must not move traffic, and the path layer must not depend on QUIC | 13, 01, 10, 12, specs/core/01-connectivity.md |
| D64 | Connectivity layer `lattice-link` ([15-link.md](15-link.md), [16-link-handshake.md](16-link-handshake.md)): it creates and authenticates peer connections with a Noise_IK handshake framed as WireGuard's (`mac1`, `mac2` and cookies under load; static X25519 key = image of the node key, so the contact and invite stay). Link control (pings, `CANDIDATES`) travels in session records. A contact other than the home relay gets one flight of an anonymous relay probe and an `INIT`; a signed `REGISTER` follows only a cookie whose relay id equals the pin. Then punching for connected peers (D63), back to relay. Owns `NetCore`, registrations, peers and their addresses, paths, punching, the UDP socket and a `LinkHandle` for bins. `lattice-quic` opens QUIC only over link peers, keeps TLS, and names no relay, pin, probe or path. One owner task (D56). Supersedes the D54 dial race; amends D63. Details below | proposed | Owner. Connectivity and QUIC change for different reasons; the path layer must not depend on QUIC (D63) | 15, 01, 10, 12, 13, specs/core/01-connectivity.md |
| D65 | Node-owned identity; the relay is an untrusted channel. A node's ed25519 node key is its only identity (NodeId). Relays have no id, no pin and no `relay.id` state. `REGISTER` is signed over `nonce`, `ts` and `cookie` with the node key. Pairing exchanges NodeId and contact; each side stores the other's NodeId and trusts it. Supersedes the relay-id parts of D50 and D54 (pin, `relay_id` map, `udp://<id>@` form), and the re-pin path of D53 and D49. Removes `relay.id_changed`, `relay.id_mismatch`, `relay.no_id` | proposed | Owner. A relay reinstall or key change broke pairs with no node change; the relay carries only sealed bytes, so its identity guards nothing. Cost: a wrong relay can refuse or delay a node (denial of service and metadata only; 03) | 01, 02, 03, 10, specs/core/01-connectivity.md, specs/core/01-connectivity.md, specs/features/settings.md |
| D66 | Worker-issued pairing on one connection method. `lattice pair` on a worker makes a `pair-id` (UUID) and a random one-time pair-key (32 bytes from the OS RNG, single use, `PAIR_TTL` 300 s; derived from nothing) and prints connect info `{contact (worker), pair-id, pair-key}`: no prefix, no version. The deck pastes it and connects through the connection library `lattice-conn` ([15-link.md](15-link.md) › Connection layer). Pairing and every later connect use the same `connect` call; the library picks the scheme from the key the sender proves with: the pair-key (a keyed hash, so the key never crosses the wire) or the deck private key (ed25519). The request carries `deck_id`, so the worker knows where to save; `deck_id` is a function of the deck's public key, and is the NodeId itself. The receiver reads `pair-id` or `deck-id` to pick the record that verifies. After pairing each side stores the other's public key; later connects use the key pair, not the pair-key. The stack is handler → `lattice-conn` → `lattice-quic` → `lattice-link`; the link punches to direct by the `lattice.connectivity.direct` setting (D63). The deck makes no invite, keeps no relay setting and registers at no relay (D65). Supersedes D47, the deck-issued invite flow of D53 (its single-owner rule stays: only `latticed` pairs), the invite and `lattice.connectivity.relay` parts of D54, and the pairing exchange of D65 (NodeIds are still trusted) | proposed | Owner. One method for pairing and later connects, one code path for the handshake and the punch. The reply to a pairing rides the connection the deck opened. Cost: the pair-key is on the user's clipboard for up to 300 s; a leak in that window lets a third party pair once (the user sees an unexpected deck in the allowlist) | 15, 16, 01, 03, specs/core/01-connectivity.md, specs/core/01-connectivity.md, specs/features/settings.md, specs/core/06-system-model.md |
| D67 | Deck renderer = a GPUI adapter (Rust, `gpui` 0.3 from crates.io) that draws the Lattice view tree. App UI logic stays in WASM viewer guests (split guest model). `lattice-deck-model` stays the renderer-agnostic sans-IO core. Targets: macOS and Linux desktop first, iOS through GPUI later, web later. Supersedes the NSH parts of D7, D14, D20, D39; amends D6 (deck adds Linux desktop) | accepted | Owner decision 2026-12-13. One Rust renderer for desktop and mobile, demonstrated by the reference PoC https://github.com/idnwit/wasm-apps-mvp | 05, 06 |

## Rejected options

| Option | Why not |
|---|---|
| iroh | Relay path is TCP (HTTPS/WebSocket); less control over layers |
| `noq` multipath in v1 | Young; kept as upgrade path behind `Transport` |
| libp2p | ~70% hole-punch success, relay v2 limits, heavy |
| Web deck in v1 (served from relay) | WebTransport + QUIC-in-WASM work; relay operator can serve malicious JS; Safari ≥ 26.4 only |
| iroh-docs for device sync | No E2E |
| Automerge + Keyhive | E2E layer is alpha |
| VT state inside the PTY-owning daemon | Upgrades kill sessions |
| NSH TSX plugins for apps | Brings JS into a Rust-only stack |
| Account server | Not needed; identity is the device list |

## D55 — Fast recovery

Context. Decks (laptops, phones) switch networks, lose them, and sleep. Today a relay registration recovers only on `KEEPALIVE` (25 s) or `SILENCE_LIMIT` (60 s), and the deck sees a dead link only at the QUIC idle timeout (30 s). A send error from the magic socket ends the QUIC connection driver (`crates/net/quic/src/socket.rs:234`; quinn 0.11.12 `connection.rs:1061`). The decisions are spread over `Relays`, the registrar task and the deck's link loop, so no test can replay a scenario.

Decision.

1. `NetCore`: one per node, sans-IO, in `lattice-quic` (module `netcore`). `lattice-transport` would need `lattice-relay-proto`, a same-row edge that .rules/architecture.md rule 1 forbids. It owns the `RelayClient`s (home and peer relays) and the routes peer → relay. M2.5 adds a `PathSelector` per peer.
2. Exactly four events (`Recv`, `Tick`, `NetworkChanged`, `SendFailed`) and two actions (`Send`, `Status{peer, path, healthy, poke}`). Config calls (`set_home`, `acquire`, `release`, `route`) stay. No `Resolve`: DNS re-resolve stays M2.5 work.
3. A network change, a wake, a local send failure, or lost stall probes open a suspect round: the registration re-registers at once. Rounds are per registration; the owner's "network epoch" became this, since no rule needed a global counter.
4. The node's sans-IO `Node` (D56) is `NetCore`'s only caller; it holds the quinn-proto endpoint and connections. A send error is packet loss, never fed into quinn-proto.
5. When a round ends, a stall heals, or a stall-ending `PONG` shows an unchanged observed address, `Status{poke}` makes `Node` call `Connection::ping()` on each connection to the peer, so lost packets go out before a backed-off PTO. The async `quinn` crate exposes no `ping`; quinn-proto does (`connection/mod.rs:1302`).
6. The endpoint's stateless reset key derives from the node key, so a restarted node ends its peers' old connections at once.
7. The deck `Link` in `lattice-deck-core` (extends `reconnect.rs`): up, stalled, lost from `Status`; a network change resets the backoff. No second supervisor.
8. QUIC idle timeout `SURVIVE_OUTAGE` = 120 s, keep-alive 5 s (proposed).

Consequences.

- Every recovery scenario is a pure event-sequence test (11-recovery-scenarios.md).
- `RelayClient` gains suspect rounds and faster retries (01-transport.md, Relay rule 13).
- `lattice-transport` gains `Transport::network_changed` and a runtime-agnostic `Conn::status_changed`; it stays free of tokio. The deck host feeds OS events.
- Each `RelayClient` owns its registration's one retry timer: 1, 2, 4, 5 s, restarted by each suspect (amended; `NetCore` rounds and their timer were removed). `NetCore` only calls `suspect`. A `REG_OK` matching either of the last 2 nonces counts, so one more network change inside a relay RTT never voids the answer (10-netcore.md, rule 13).
- A dead peer shows `stalled` within 3–10 s, but `lost` only after a close, a stateless reset, or 120 s.
- A poke is congestion controlled: with bytes in flight at the congestion window, it waits for a PTO (12-node.md › Busy peer).
- `stalled` is a new user-visible state: the canvas and simulator change first (design-change.md).
- Direct-only mode (relay `none`) runs in the same `Node` and stays best effort until M2.5 adds direct routes.

Amended: the wake check reads only the wall clock jump; a suspended process is caught by the peer ping 2–3 s later (10-netcore.md, rule 9).

Amended by D58: the QUIC-traffic stall check (decision 3's "lost stall probes", the consequence "stalled within 3–10 s"), the stall probes, the poke on a stall-ending relay `PONG` (decision 5), the `PathSelector` of decision 1, and the best-effort health of direct-only mode: a direct connection is a pinged path. The 5 s keep-alive of decision 8 is unchanged.

Supersedes nothing. It amends Relay rule 13; specs/core/01-connectivity.md Reconnect rules 8–10 (adds 10a) and rule 12 (a stalled link is not down); specs/features/workspaces-sessions.md (adds rule 19); and the QUIC idle timeout in `lattice-quic` (30 s → 120 s). It resolves the two Reconnect TBDs in specs/core/01-connectivity.md.

## D56 — Ownership: no locks

Context. The network stack shared state through `Mutex`es (`socket.rs`: `relays`, `vaddrs`), and quinn's endpoint mutex made a poke from the receive path deadlock (D55 review). Shared mutable state also blocks deterministic tests of the whole stack.

Decision.

1. Every piece of mutable state has exactly one owner: a task or thread that holds it by `&mut`. Others reach it only through a bounded channel, with a oneshot for the reply.
2. A sans-IO core takes `&mut self` and has one caller.
3. Forbidden in our code: `Mutex`, `RwLock`, atomics, `Cell`, `RefCell`, `OnceLock`. Dependencies may lock inside.
4. Allowed: tokio `mpsc` (bounded), `oneshot`, `watch`, `broadcast`; std `sync_channel`; futures-channel `oneshot`; `Arc` of immutable data; `flock` between processes.
5. Enforced by clippy `disallowed_types` at `deny`. Exceptions are per site, signed off by the owner, and listed in .rules/architecture.md › Lock exceptions. Permanent ones: the `thread_local` `RefCell` of `lattice-app-guest`, the `REVISIONS` `Cell` of `lattice-state`, the glyph cache of `lattice-deck-ui` (historical; removed with the NSH adapter by D67, and `lattice-deck-gpui` has no such exception), the `Actions` `RefCell` of `lattice-app`.
6. Networking: the async `quinn` crate goes. Each node has one sans-IO `Node`: `Node::handle(now, wall, input) -> outputs`. It holds `NetCore`, the `quinn_proto::Endpoint` 0.11.19, every connection, stream buffers, routes, and connection reuse (D4). A thin tokio owner task runs it on one UDP socket, which carries both legs of the dial race; the per-dial transports of M2.13 go. Handles (`QuicTransport`, `QuicConn`, send and receive streams) hold a bounded `mpsc::Sender<Cmd>` and get oneshot replies. Callers' existing `Transport` and `Conn` methods do not change; `network_changed` and `status_changed` are added ([12-node.md](12-node.md)).

Consequences.

- quinn-proto gives what quinn hides: `Connection::ping()` (`connection/mod.rs:1302`) and `path_changed(now)` (`:1427`). Version 0.11.19 has no `handle_network_change`.
- Lost: quinn-udp GSO, GRO and ECN. Acceptable at the 1200-byte relay MTU.
- Gained: deterministic whole-stack tests. The harness drives two `Node`s directly over a fake datagram pipe, with injected `now`, a seeded quinn-proto RNG, a seeded connection-ID generator factory and a seeded rustls `CryptoProvider`. No tokio, no socket. TBD: quinn-proto's remaining `rand::rng()` calls (12-node.md › Harness and determinism).
- `MagicSocket`, `socket/wait.rs` and the peer maps in `conn.rs` are deleted; `latticed`'s relay pins moved into `Node` (ROADMAP M2.14), and later back to `latticed`: relay pins belong to hosts (D54).
- Non-network state moves to owners too (ROADMAP M2.15).
- Amends D3: quinn-proto in our own loop replaces quinn over our `AsyncUdpSocket`. quinn stays path-blind on virtual addresses.

## D57 — quinn-proto fork for the busy sender

Superseded by D61: the fork is gone. Kept for the record.

Context. S11 (11-recovery-scenarios.md): the worker streams at its congestion window when the deck's network drops. quinn-proto 0.11.19 counts the data space as ack-eliciting while stream data is pending (`connection/mod.rs:553–558`) and skips the whole space when the window is full (`:606–620`), its ACK frame included. So the blocked worker never ACKs the deck's PING or retransmission, the deck has no newer packet number to acknowledge, and the worker's lost packets stay in flight until its PTO: 6.2 s after a 20 s outage in the harness (`a_busy_sender_recovers_on_the_peers_ack`).

Options checked. (a) Public API only: `Connection::path_changed` resets the congestion controller and RTT but not the bytes in flight (`paths.rs:142–155`), so the space stays blocked once in flight reaches the initial window; `ping()` is itself congestion controlled. No other public call writes an ACK or a loss probe. (b) The receiving side: the deck can only ACK packets it received, and the blocked worker sends none. (c) A patch: chosen.

Decision.

1. `vendor/quinn-proto` is a verbatim copy of the crates.io 0.11.19 package (licenses kept: MIT or Apache-2.0) and is wired in with `[patch.crates-io]`. The workspace excludes `vendor`, so it is never linted or measured as ours.
2. The patch, in `Connection::poll_transmit`: when the window blocks the 1-RTT space and it owes an ACK (`pending_acks.can_send()`), it sends one packet with the ACK frame and a PING instead of skipping the space. The data waits for the window. The PING makes the peer acknowledge the newest packet number at once, which runs the worker's loss detection.
3. Limits. Only the 1-RTT space; the Initial and Handshake spaces skip as upstream does. Only in the first datagram of a transmit, and nothing coalesces onto it. Only when the ACK frame and the PING both fit; otherwise the space is skipped as upstream does, and a PING never goes out alone.
4. A deliberate deviation from RFC 9002. The packet is ack-eliciting and counted in bytes in flight, so it is not an ACK-only packet. Section 7 exempts only ACK-only packets from congestion control, and section 6.2.4 covers only PTO probes. Both justify the patch by analogy only. It bypasses the pacer's delay check, but `finish_and_track` still charges its bytes to the pacer.
5. Cost: at most one ACK+PING packet beyond the window per due ACK, that is per 2 incoming ack-eliciting packets or per `max_ack_delay`. Two blocked peers make each other owe ACKs, so they exchange ACK+PING packets while both stay blocked. Measured in `two_busy_senders_recover_together` (both sides send 400 KB at the window): 126 PINGs in 455 datagrams from the deck in 1.2 s; PINGs never outnumber ACKs, and the exchange ends with the traffic.
6. Drop the fork when upstream sends ACKs from a congestion-blocked space; until then any quinn-proto update re-applies the patch (search `lattice patch`).

Open cases, unchanged by D58:

- 2a: both sides blocked and neither owes an ACK. Recovery waits for the first PTO probe: 7.26 s after a 20 s outage (`two_busy_senders_recover_together`). A PTO probe on "path back" would fix it and conforms (RFC 9002, section 6.2.4), but adds a second fork patch.
- 2b: in two-way bulk at the window, about 28% of the deck's datagrams are ACK+PING (126 of 455).
- ACK-only: sending the due ACK without the PING conforms (RFC 9002, section 7) and ends 2b. In the S11 harness it recovered in 5.165 s (6.18 s with no patch, 0.1 s with ACK+PING), unless the deck sends an ack-eliciting packet soon after.
- ~~TBD: fix 2a with a PTO probe, and keep ACK+PING or move to ACK-only?~~ Resolved by D61: a PTO probe on the peer's return, no ACK+PING.

## D58 — Path control by peer ping

Context. D55 detects a stall from QUIC traffic: 3 s of silence with unanswered ack-eliciting sends, or 10 s (2 missed keep-alives) when idle. That needs ack-eliciting tracking in `Node`, gives no RTT while idle, and misses an idle worker's rebinding for up to 8 s. The M2.4 `PathSelector` falls back to the relay after 2 s of direct silence, so it also falls back on every idle link (silent for the 5 s keep-alive), and it is not driven by the socket. The owner requires a good path selected within 1–3 s, and an RTT known while some path is alive.

Decision ([13-path-control.md](13-path-control.md); all numbers proposed).

1. Wire: `PEER_PING` `[0x30][t 8]` and `PEER_PONG` `[0x31][t 8]`, `t` = a random per-node base + `now` in µs. `PEER_PONG` echoes `t` on the same path. The `PEER_` prefix keeps them apart from the relay `PONG` (`0x04`). Raw on a direct path, as a `SEND`/`RECV` payload on the relay path. The relay binary is unchanged; the first-byte split of the `lattice-relay-proto` codec changes (`0x30–0x3F` is peer control).
2. One 1 s node tick pings every path of every connected peer, and runs round retries and relay timers.
3. Per path: `rtts[3]` (RTT = min), `missed`, `better`. Alive with a sample and `missed < 2`. A send error is a lost packet (FR1): its ping counts as missed.
4. `healthy` = some path alive (or new). `Status{path, poke}` on a switch, or on the first `PEER_PONG` after all paths were dead. `PathInfo.rtt` = the current path's RTT, so a `stalled` link shows none.
5. Pure `select`: failover to the lowest-RTT alive path when `current` dies; upgrade after 2 consecutive rounds whose fresh newest sample beats the current RTT by `max(10 ms, rtt/5)`, so one outlier counts once; every switch resets the counters. No `path_changed`, no duplicate window.
6. A network change or wake pings at once, keeps the suspect rounds, and marks no path dead. A round's `REG_OK` pings that relay's peers. A dead relay path opens its registration's suspect round at once.

Consequences.

- Deleted: the D55 stall check (`STALL_SILENCE`, `STALL_IDLE`, `unanswered_since`, `Tick.sent`, ack-eliciting tracking), the stall probes (`STALL_PROBE`, `PROBE_LOSS`, the poke on a relay `PONG`), and `PathSelector` (`crates/net/transport/src/path.rs`, `tests/path_sim.rs`) with its idle-fallback bug (ROADMAP M2.16).
- Kept: the relay `KEEPALIVE` (only it extends the 90 s `ttl` without a relay change), the QUIC keep-alive (5 s, unchanged), the suspect round on a network change.
- A stall shows 2–3 s after a failure, idle or busy; recovery timelines: 11-recovery-scenarios.md.
- The 1–3 s bound is on path selection. A failover TTR adds 2 RTTs of the new path for QUIC: up to 3.12 s at a 60 ms RTT.
- Costs about 230 B up per peer per second on both paths, and 4 relay packets each way per pair per second.
- D57 is unchanged: pings pass a congestion-blocked connection but do not unblock it. (Superseded: D61 unblocks it on the first `PEER_PONG` after an outage.)

Amended: while a peer has one path, the selector code (`select`, the better counts, the margins) is parked until M2.5. Its rules stay in 13-path-control.md › Selector. Un-parked by D63 (M2.5).

Why. One mechanism gives liveness, health, RTT, direct validation and NAT bindings, outside QUIC congestion control, with no quinn-proto change and pure, testable rules. Simplest code that meets the 1–3 s bound.

## D61 — Warp to the PTO instead of the fork

Context. D57 forked quinn-proto to unblock a busy sender (S11), with a deliberate RFC 9002 deviation and a patch to carry on every update. Two cases stayed open: both sides blocked (2a: 7.26 s) and ACK+PING traffic in two-way bulk (2b: 28% of the deck's datagrams). The owner asked to drop the fork and keep the code simple.

Decision.

1. Build on crates.io `quinn-proto` 0.11.19, unpatched. Delete `vendor/quinn-proto`, the `[patch.crates-io]` entry and the workspace `exclude`.
2. Warp: on a `Status{healthy, poke}` that turns a connection from unhealthy to healthy (the peer's first `PEER_PONG` after every path was dead, D58 rule 4), `Node` pokes it as before. Then it reads `poll_timeout()` and calls `handle_timeout` at that instant, at most twice (12-node.md › Busy peer).
3. After an outage the backed-off PTO is the timer that matters. Its probes pass the congestion window (RFC 9002, section 6.2.4), and the peer's ACK of them runs loss detection. So the window frees without a deviation.
4. Twice, because the QUIC keep-alive is often first: every ack-eliciting send rearms it (5 s), and the PTO backs off past that. A fired keep-alive only queues a PING, as the poke did.
5. A warp fires only timers before `last_rx + SURVIVE_OUTAGE`: the idle timer is never earlier, so a warp never ends a connection (FR5). `last_rx` is the one new field: when the connection's last QUIC datagram came.

Measured in the harness (relay RTT 20 ms):

| Case | D57 fork | Unpatched | D61 warp |
|---|---|---|---|
| S11, 20 s outage, `a_busy_sender_recovers_on_the_peers_ack` | 0.1 s | 8.13 s | 1.1 s |
| 2a, 20 s outage, `two_busy_senders_recover_together` | 7.26 s | 11.9 s / 12.0 s | 1.16 s, both sides |
| 2b, PINGs sent by the deck during recovery | 126 in 455 datagrams | — | 1 (its poke) |
| Busy deck, 40 s outage, `a_busy_sender_recovers_after_a_40_s_outage` | — | — | 0.14 s (37 s with a 30 s warp cap) |
| Busy deck, 100 s outage | 1.12 s | connection ends | connection ends |

The unpatched times are on the current code; D57's 6.18 s was measured before D58.

Consequences.

- S11 TTR rises from 0.18 s to about 1.15 s: the worker warps only when its own next tick's `PEER_PONG` heals it (≤ 1 s). Within FR5 (≤ 2 s); the S11 harness bound moves from 200 ms to 2 s.
- 2a recovers like S11; 2b is gone: no PING goes out beyond the window except PTO probes.
- No patch to re-apply on a quinn-proto update. `Node` still names only public quinn-proto API.
- No fixed warp cap: a 30 s cap missed the PTO after a 40 s outage (37 s TTR). The idle bound (rule 5) is the only limit.
- TODO: quinn-proto does not say which timer is next. Another one (an ACK delay, the pacer) may fire instead of the PTO; the PTO then waits as before. Or the PTO fires twice: 4 probes, not 2.
- TODO: a loss too short to kill a path (fewer than 2 missed pings) warps nothing. A busy sender then waits for its PTO, as upstream. A ping blip with no QUIC outage may warp a pending loss-time timer: packets declared lost early, the window halved once.
- TODO: a busy sender after an outage of over 60 s (between 60 s and 70 s in the harness): its backed-off PTO lies past its idle timer, so nothing warps. The idle peer's connection times out, and the link redials and resumes by cursor (S5). The fork kept this connection. See specs/core/01-connectivity.md, FR5.

Why. Conforms to RFC 9002, deletes the fork, and is one small function, one call site and one field.

## D62 — Per-crate versions and releases

Context. One workspace version tagged `vX.Y.Z` released every binary for any change. `latticed-proc` sat outside it: a version bumped by hand on every change to it or `crates/hosts/proc/`, checked by `scripts/check-proc-version.sh`. A dev build had the same version as the last release, so the installer could not tell builds apart and the daemon needed `upgrade --force`.

Decision.

1. Every workspace crate has an inline `version`; `[workspace.package]` has none. `latticed-proc` keeps `1.0.1`, every other crate starts at `0.1.0`.
2. release-plz bumps every crate from its Conventional Commits. A changed library gets a patch bump at least, and so does every crate that depends on it, transitively. Nobody bumps a version by hand.
3. Every crate gets a tag `<package>-vX.Y.Z` and a changelog. The five binaries also get a GitHub release: `latticed`, `latticed-proc`, `lattice`, `lattice-deck`, `lattice-relay`. A binary's changelog names the libraries it took.
4. Each binary release holds only its own assets: `<package>-<target>.tar.gz` (`lattice-deck-aarch64-apple-darwin.zip` for the deck), each with `.sha256`, and `versions.txt`. The relay image gets `X.Y.Z` and `latest` only from a `lattice-relay` release.
5. Two rolling releases. `stable` holds the newest release of each binary; each binary release replaces its own assets there. `dev` holds a build of every binary from the newest commit on `main`.
6. `versions.txt` has one line per binary: `<package> <version>`, the version as its `--version` prints it.
7. Build version: CI sets `LATTICE_BUILD_SHA` to the first 12 hex digits of the commit. Every binary with a `--version` prints `X.Y.Z+<sha>` then; a build without it prints `X.Y.Z`. The deck has no `--version`; its app bundle gets `X.Y.Z` and the CI run number as its build.
8. `install.sh --version stable|dev` picks a channel; it downloads a binary only when the channel lists another version than the installed one ([specs/features/settings.md](../specs/features/settings.md) rules 53a–53h).
9. First release: crates without a tag are released at their current version. The first release PR tags every crate once and creates the five binary releases.

Consequences.

- `latticed-proc` follows rule 2 like every crate: a change to it or to `lattice-proc-*` bumps it. `scripts/check-proc-version.sh`, its test and the CI job `proc-version` are gone (14-proc-state.md rules 20–22).
- `Hello.proc_version` and `latticed-proc upgrade` compare the full build version, so a dev build of another commit upgrades in place. `--force` stays for a local build without a sha.
- A library-only change still releases every binary that links it, with a changelog line that names only the library.
- A release of several binaries starts one artifact run per binary. Their `stable` updates are serialized; each rereads every binary's newest release and repairs missing assets, so a cancelled pending update loses nothing. A release that lacks an asset keeps the older version in `stable` and fails the update.
- `install.sh --version vX.Y.Z` is gone: no tag names the whole product. Pinning one binary is open (specs/features/settings.md › Install).

Amended 2026-12-23. Rules 4 to 8 and the last consequence no longer apply. A product tag `vX.Y.Z` names the set of programs built together, and `dev` follows `main` ([specs/operations/01-install-update.md](../specs/operations/01-install-update.md)). Crates keep their own versions and tags.

Why. Each binary ships when it changes, and the installer replaces only what changed. Versions come from commits; nobody bumps them by hand.

## D63 — Hole punching with end-to-end candidates

Context. M2.5 needs a direct path next to the relay one. The draft wire had the relay coordinate punching (`PUNCH_REQ` → `PUNCH_GO`) with a relay-drawn punch nonce. D58 replaced the punch probes by `PEER_PING`, which has no nonce field. Candidates that travel in clear through the relay are not authenticated: anyone who can spoof the relay's source address could inject an address that answers pings, and `select` would move QUIC there. A first draft checked a direct path with an authenticated QUIC packet; the owner rejected it, since the path layer must not depend on QUIC.

Decision ([13-path-control.md](13-path-control.md) › Direct paths; all numbers proposed).

1. Exchange end to end: `CANDIDATES [0x32][dst node_id 32][seq 8][n 1][addr 18 × n][sig 64]`, `n ≤ 8`, a peer control message inside `SEND`/`RECV`. The relay only carries it. `PUNCH_REQ`/`PUNCH_GO` (`0x20`/`0x21`) are dropped; the types stay unassigned.
2. No punch nonce. A node answers pings only from addresses it takes QUIC from, which include its tracked peers' candidates. The random `t` ties a punch `PEER_PONG` to its `PEER_PING`.
3. Candidates: the relay-observed address of each registration, then the LAN addresses of interfaces that are up and not loopback, in the socket's family, with the socket's port. One new dependency lists the interfaces: `if-addrs` (MIT OR BSD-3-Clause; only `libc` on Unix). IPv6 dual stack and port mapping come later.
4. A punch round pings each candidate every `PUNCH_INTERVAL` = 100 ms for `PUNCH_BUDGET` = 5 s. It starts when a node announces (the relay connection is up, or an accepted `REG_OK`: network change, wake, new observed address) or gets a changed list. No periodic re-punch. No birthday probing: symmetric NAT stays on the relay.
5. Authenticity: the sender signs `"lattice/1 candidates" || dst || seq || n || addrs` with its node key; `seq` is its wall clock in ms, kept increasing. The receiver verifies under the peer's NodeId it knows from pairing (the contact's node id, checked by TLS), checks `dst` is itself and `seq` is above the last accepted, and drops anything else whole. Only a candidate becomes a direct path.
6. `select` is un-parked over the path list (relay first, then direct paths); rule 21 is unchanged: a new `current` is kept.

Consequences.

- The relay binary does not change. `lattice-relay-proto` gains `Candidates` and `SignedCandidates`; `NetCore` gains the path list, candidates, the `seq` guard and punch rounds.
- A forged `CANDIDATES` costs one signature check and sends nothing.
- The relay sees both peers' LAN addresses in clear (13-path-control.md › Limitations 7).
- The owner plans a connectivity layer (relay and p2p, `accept`, `send`/`recv` by abstract address) with QUIC above it only multiplexing streams; the punch state may land there after a refactor that separates `NetCore` from `lattice-quic`. Done by D64: the punch state, the `seq` guard, the path list and `select` live in `lattice-link`; `CANDIDATES` becomes an encrypted session record, so its signature goes and rule 32's checks are the session's.

Why. Keeps the relay a pure channel, as the owner asked, and closes the injection hole with the node keys the peers already trust, without QUIC.

## D64 — Authenticated connectivity layer under QUIC

Context. `lattice-quic` holds two jobs: connectivity (`NetCore`, registrations, the dial race, virtual addresses, demux) and the quinn-proto adapter. D63 needs the path layer to trust peers without QUIC. The D54 race opens a QUIC leg toward an address before the dialer knows what answers there, and allows two legs per NodeId. A first D64 draft kept QUIC as the only authenticator; its review found that unauthenticated sources could take peer addresses and that endpoint answers were dropped. The owner chose a link that authenticates peers itself. Two reviews of a home-grown signed handshake still found replay, DoS and recovery gaps; the owner then chose a WireGuard-style Noise_IK handshake.

Decision ([15-link.md](15-link.md), [16-link-handshake.md](16-link-handshake.md); numbers proposed).

1. New brick `net/link`, crate `lattice-link`, kind adapter. It owns `NetCore` (10-netcore.md, rules unchanged), registrations and relay id checks, relay statuses and the home relay, the link handshake and sessions, link peers and their `PeerAddr`s, contacts, the dial flow, demux and `SEND`/`RECV` wrapping, paths, `select`, candidates and punching (D58, D63), the UDP socket and the LAN list.
2. Handshake: `Noise_IK_25519_ChaChaPoly_BLAKE2s`, framed as WireGuard's: `INIT` (185 bytes), `RESP` (89), `COOKIE_REPLY` (61), with `mac1` keyed by the responder's public key and, under load, `mac2` keyed by a cookie that proves return routability before any Diffie-Hellman. The encrypted payload carries the NodeId, a boot id and an `INIT` counter, which stop replayed `INIT`s without a clock. An 8-byte `tag`, keyed from the static-static Diffie-Hellman and fresh per ephemeral (random for an untrusted pair), marks an `INIT` between NodeIds the host trusts (`LinkHandle::trust`, at most 256); such pairs keep their own share of the handshake budget under a flood. A tag is checked only against the keys its source names (the `RECV` `src`, or at most 4 trusted peers at that address); replays and overflow fall through to the proven share. `tag_key` and `tag` live in `lattice-key`. The responder drops an `INIT` whose static key is not the image of its NodeId. Crossing handshakes converge on the session initiated by the lower static key. The initiator knows the responder's static key from the contact; the responder learns the initiator's, so pairing with an unknown peer works. Implemented on `snow` with our own `CryptoResolver` (`curve25519-dalek`, `chacha20poly1305`, `blake2`); the step-3 audit and maintenance check passed, pinned `>= 0.10.3` (15-link.md › Crypto crate).
3. Keys: the X25519 static key is the birational image of the ed25519 node key, so the NodeId in the contact names it and the invite does not change. Non-canonical, small-order and torsion NodeIds and all-zero Diffie-Hellman results are refused. `−A` shares `A`'s static key and only `A`'s holder can use it, so one peer per static key. Peers are keyed by NodeId. The handshake signs nothing.
4. Sessions: after the handshake, link control travels in `DATA` records (ChaCha20-Poly1305, 64-bit counter, replay window): `CONFIRM`, `PING`, `PONG`, `CANDIDATES`. No per-message signature; `CANDIDATES` from step 7 (M2.5). Held peers rekey at 120 s and on each accepted `REG_OK` or `NetworkChanged`; their last keys stay valid until a newer session confirms or `SURVIVE_OUTAGE` = 120 s passes without a record, so an outage across the rekey moment keeps the session; no session sends past 360 s; the peer then re-handshakes until a session confirms or QUIC's idle timeout ends the connection. Unheld keys die at 180 s. `CANDIDATES` is acked (`CANDIDATES_ACK`) and resent; a dead direct path starts a punch round.
5. A link peer, and its `PeerAddr`, exists only after key confirmation. Half-open handshakes, unheld peers and grace peers are bounded per source and node-wide; eviction takes from the source with the most unheld peers; held peers are never evicted. `HANDSHAKES` = 128 per second splits into trusted, proven (`mac2`, fair per source, a relay's `RECV` `src` counting as a source) and open shares. Punching runs only for connected peers, never for a grace or dial hold. `PeerAddr`s come from a pool of 4,096, 256 reserved for trusted NodeIds, and return to it once nothing names them; a full pool refuses the session. A new session for a known NodeId keeps its `PeerAddr`.
6. `UNKNOWN_INDEX [0x37][receiver 4]` answers a record for a lost session, rate-limited per source (per relay and `src` through a relay); it only starts a handshake, sent on the relay path too, so a peer restarted behind a punched path recovers, and it never removes anything. A completed handshake pokes the peer's connections on both sides. So a restart of either side resets the old connection within `TICK` plus 3 RTTs after the restarted node's `REG_OK`.
7. Dial (owner decision): the own home relay runs the handshake through `SEND`. Any other `host:port`, pinned or not, gets one flight of an anonymous relay probe and an `INIT`. A signed `REGISTER` goes only after a `COOKIE` whose relay id equals the pin (or pins it on first contact); a valid `RESP` wins and reports a pin as wrong. No QUIC packet goes out before a session. Then candidates and punching run for connected peers (D63); `select` falls back to the relay. `DIAL_BUDGET` covers the dial up to an established QUIC connection. The D54 race and its tests go.
8. `lattice-quic` opens connections only to `PeerAddr`s, accepts only from peers with a session, and sends every endpoint answer through the link. It keeps TLS with raw public keys on top (owner decision); a TLS NodeId other than the link's closes the connection. It names no relay, pin, probe or path.
9. Bins hold a `LinkHandle` (`set_home`, relay statuses, `reach(contact, pin)`, `trust(Vec<NodeId>)` fed from the host's paired list at start and on each change, `local_addr`, `advertise_ip`); hosts keep only `Transport`/`Conn`, and `LinkStatus` flows up through `Conn::status_changed`. `Transport::network_changed` stays.
10. One owner task runs both cores; `Node` holds `LinkCore` and passes handle calls to it unread (D56). Two tasks were rejected: pull-time routes, the held datagram, same-step poke and warp, and one event order for the harness.
11. Edges per step (15-link.md › Edges): `link -> relay-proto`, `link -> transport`, `quic -> link` at step 1; brick `link-session` (`link -> link-session`, `link-session -> relay-proto`) and crypto bans from the step-3 dependency tree at step 3; `tokio` at step 4; `link` exported to `latticed` and the deck at step 5; `quic -> relay-proto` dropped at step 6, test scope included (frames come from the `harness` feature). `quinn-proto` stays `lattice-quic` only.
12. One shared test support: `lattice-link` feature `harness`, enabled only by dev-dependencies.
13. Delivery: feature PRs with tests first (15-link.md › Steps), each green on its own; M2.5 then lands only in `lattice-link`.
14. Budget (owner sign-off): `lattice-link` ≤ 4,000 lines, tests excluded, through D64 steps 2–6 and M2.5; re-measured after M2.5 and lowered if well under. Step 2's PR sets it. Amended at step 3 (owner, 15-link.md, open question 11): `lattice-link` ≤ 6,000 through M2.5, and the session crypto splits out (Consequences).

Consequences.

- Supersedes specs/core/01-connectivity.md, rule 19a (the race), its tests in 01-transport.md › Path invariant 7, and 12-node.md, rules 8–9 and invariant 11.
- Amends D55 decision 1 and D56 decision 6 (`NetCore` and its caller move), 12-node.md, rule 11a and invariant 6, and D63: `CANDIDATES` becomes a session record, so its signature goes and `seq` stays for order; rules 28–30 and 32 count connected link peers. The signed `0x32` codec stays unused until step 7 deletes `SignedCandidates`. Why: the session already authenticates the peer with the key D63 trusted, the record is also encrypted, so the relay no longer sees LAN addresses, and no ed25519 signature or verification remains on the path.
- A dial whose session expired adds one deck–worker RTT before QUIC: S5 and S12 0.36 s, S6 0.92 s, all ≤ 2 s; an outage of 60–120 s across the rekey moment recovers as S4 (S13, 0.18 s) (11-recovery-scenarios.md).
- Only the target learns the dialer's identity from an `INIT`; a relay sees the dialer's NodeId only in a `REGISTER`, sent only after the relay proved the pinned id.
- One node key serves ed25519 and X25519.
- Step 3 measured `lattice-link` at 4,815 lines against 4,000. The owner chose split and raise (15-link.md, open question 11): the session crypto (the `CryptoResolver` on `snow`, `INIT` and `RESP` with their macs, cookies, the handshake budget, sessions and the replay window) is a new sans-IO leaf `net/link-session`, crate `lattice-link-session`, used only by `lattice-link` and the only user of `snow` and `chacha20poly1305`; budget 1,350 lines. `lattice-link` keeps peers, the dial flow, relays and the harness, at 6,000 lines through M2.5, re-measured after M2.5.
- A wrong key at `host:port` fails `mac1` there: the dialer sees `transport.unreachable`, not `transport.identity_mismatch` (owner decision, 15-link.md, open question 9).

Why. The path layer authenticates with the keys peers already trust, on a handshake design with a long record (WireGuard), so candidates, paths and endpoint answers no longer wait on QUIC, and callers never pick a path.

## D67 — GPUI deck renderer over the view tree

Context. D7 put the deck UI on NSH; the R4 harness (`bins/deck` with the NSH adapter `lattice-deck-ui`) is validated only on GTK 4 under X11/Xvfb. The project owner decided on 2026-12-13 to move the deck UI to GPUI plus WASM, following the reference PoC [wasm-apps-mvp](https://github.com/idnwit/wasm-apps-mvp).

Decision.

1. The deck renderer is a GPUI adapter, written in Rust, on `gpui` 0.3 from crates.io.
2. The adapter draws the Lattice view tree ([../specs/app_sdk/01-view-tree.md](../specs/app_sdk/01-view-tree.md)) and emits Lattice input events ([../specs/app_sdk/02-input-events.md](../specs/app_sdk/02-input-events.md)).
3. The adapter holds no app logic and no app-specific branches.
4. App UI logic stays in WASM viewer guests on the deck.
5. App state logic stays in WASM runner guests on the worker.
6. Rules 4 and 5 are the split guest model of [../specs/app_sdk/15-wasm-runtime.md](../specs/app_sdk/15-wasm-runtime.md): one package, a viewer world and a runner world.
7. `lattice-deck-model` stays the renderer-agnostic sans-IO core; it never names GPUI.
8. Deck targets, in order: macOS and Linux desktop first; iOS through GPUI next; web later.
9. When iOS enters the roadmap stays open ([../ROADMAP.md](../ROADMAP.md) › Open questions).
10. 100% Rust stays; the product has no JS or TS.
11. The NSH `bins/deck` harness and the NSH adapter in `lattice-deck-ui` were temporary; the GPUI deck replaced them in R4 (WP4b).

Reference PoC (non-normative). Lattice follows these patterns of the reference; it copies no contract from it.

| Pattern | Reference source |
|---|---|
| Renderer is a dumb interpreter of a data tree; it forwards intents verbatim and diffs consecutive trees | `docs/rfcs/pt-0003-scene-contract.md`, `crates/adapters/ui-gpui/` |
| Split guest model: authoritative logic guest on the host, pure view guest on the client | `docs/rfcs/pt-0004-split-guest-model.md` |
| Runtime port: `instantiate` and `call`, with limits, over interchangeable runtimes | `docs/rfcs/pt-0005-wasm-runtime-port.md` |
| Minimal delta session: fold deltas into a replica, rerun the view, diff the tree | `docs/rfcs/pt-0006-minimal-delta-session.md`, `crates/kits/app-client/` |
| GPUI on mobile | `mobile/ios-demo/` (crates.io `gpui`), `mobile/android-demo/` (vendored backend) |
| Versions | `Cargo.toml`: `gpui = "0.3"`, `gpui_platform = "0.3"` |

Where Lattice differs from the reference.

| Concern | Reference | Lattice |
|---|---|---|
| UI data | Scene JSON (PT-0003) | Lattice view tree and its encoding ([../specs/app_sdk/01-view-tree-encoding.md](../specs/app_sdk/01-view-tree-encoding.md)) |
| State to the client | WebSocket rooms, `changes` broadcast | Lattice sync replicas over QUIC and RPC ([../specs/core/04-sync-protocol.md](../specs/core/04-sync-protocol.md)) |
| Client actions | `action` and `action_result` frames | RPC intents ([../specs/core/03-rpc.md](../specs/core/03-rpc.md)) |
| Precedence | — | The reference is non-normative; where it differs, Lattice specs apply |

Consequences.

- Supersedes the NSH part of D7, D14, the NSH part of D20 and D39, and open question 5. D14's TSX-plugin rejection is moot.
- Amends D6: the deck adds Linux desktop. Android stays not planned; the reference's Android proof needs an unmerged GPUI backend.
- The Linux gates install `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev` for the GPUI deck binary; GTK 4 left with the NSH harness.
- D21's pin reason (NSH 0.7) lapses; the pin itself stays until changed deliberately.

Open points.

- ~~TBD: which Linux system packages and display server does the GPUI deck need?~~ Resolved in WP4b: the adapter library and its headless tests need no system package. The `lattice-deck` binary enables `gpui_platform` features `x11` and `wayland` and builds with `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev`. It runs on X11 or Wayland; CI builds and tests it without a display server.
- ~~TBD: does `gpui` 0.3 build on the pinned toolchain (D21), or does the pin move?~~ Resolved: `gpui` 0.3.0 builds on the pinned 1.100.0; the pin stays.
- ~~TBD: does Lattice depend on `gpui_platform` 0.3 directly, as the reference does?~~ Resolved in WP4b: only the `lattice-deck` binary, for the window platform, and the adapter's tests, for the headless test platform. Library crates never do.
- ~~TBD: which crate holds the GPUI adapter: a new brick, or `lattice-deck-ui` rewritten?~~ Resolved: a new brick `hosts/deck-gpui` (`lattice-deck-gpui`). Reason: the migration ran in parallel; WP4b removed `lattice-deck-ui` with its harness.
- TBD: how is the iOS deck packaged and signed with GPUI (D6 says sideloaded)?
- TBD: which WASM runtime runs viewer guests on iOS (open question 6)?
- TBD: does the GPUI adapter draw terminal rows itself, and at what throughput?
- ~~TBD: how does the GPUI deck capture screenshots for GUI verification (17-dev-compose.md, DC-4)?~~ Resolved in WP4b: `gpui` test support renders a window offscreen through the `wgpu` headless renderer to an RGBA image, with no display server. It needs a Vulkan driver; Mesa lavapipe works. The `lattice-deck` capture test writes proof screenshots of the running deck to [../screenshots/](../screenshots/).

Why. One Rust renderer covers desktop and mobile; the reference renders WASM-produced UI through GPUI on desktop and has GPUI proofs on iOS and Android. The view tree and `lattice-deck-model` stay renderer-agnostic, so the renderer stays a replaceable adapter.

## Open questions

1. Name of our status escape sequence and its payload format (D17).
2. UDP-blocked networks: add a TCP/WebSocket relay path later?
3. ~~Relay federation: deck and worker on different home relays?~~ Resolved by D49.
4. Recovery when every deck is lost: offer a recovery key?
5. ~~NSH: iOS sideload packaging on a device; Terminal element throughput and token colors.~~ Superseded by D67; the GPUI questions live in D67 › Open points.
6. iOS viewers: interpreter (Pulley / wasmi) on device, or run on worker?
7. WIT world v1: exact host widget set and versioning scheme.
8. App runtime on worker and deck: wasmtime component model (WASI 0.3) confirmed?

## Sources

- Own transport: Tailscale NAT traversal https://tailscale.com/blog/how-nat-traversal-works/ · iroh on multipath https://iroh.computer/blog/iroh-on-QUIC-multipath · noq https://iroh.computer/blog/noq-announcement , https://docs.rs/crate/noq/1.2.0 · RFC 7983 demux
- WebTransport (for later web): https://caniuse.com/webtransport · https://developer.mozilla.org/en-US/docs/Web/API/WebTransportDatagramDuplexStream/maxDatagramSize
- NSH (superseded by D67, historical): https://nsh.dev/ · https://nsh.dev/docs/platforms.md · https://nsh.dev/elements/terminal.md · https://nsh.dev/docs/sandbox-and-capabilities.md
- Sync: mosh SSP https://mosh.org/mosh-paper.pdf · Loro https://loro.dev/blog/v1.0 · iroh-docs https://github.com/n0-computer/iroh-docs · Keyhive https://www.inkandswitch.com/keyhive/notebook/
- Worker: shpool https://github.com/shell-pool/shpool · systemd fd store https://systemd.io/FILE_DESCRIPTOR_STORE · Claude Code hooks https://code.claude.com/docs/en/hooks
- GPUI deck (D67): https://crates.io/crates/gpui · reference PoC (non-normative) https://github.com/idnwit/wasm-apps-mvp
- Apps: herdr https://herdr.dev/ · Zellij permissions https://zellij.dev/documentation/plugin-api-permissions · WASI 0.3 https://bytecodealliance.org/articles/WASI-0.3 · Pulley https://docs.wasmtime.dev/examples-pulley.html
