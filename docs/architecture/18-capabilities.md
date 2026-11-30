# 18 — Capabilities

Status: draft
Owns: the capability core: who does what (runner, deck, viewer), `Needs`, `Env`, `Got`, `Cx`, `Ctx`, the capability contract and macro, the core ABI, manifest `[caps.*]`, `[ports.*]`, `[secrets.*]`, `runner = "none"`, versioning, discovery, determinism rules.
Each capability: [../caps/README.md](../caps/README.md). App model: [06-apps.md](06-apps.md). Decisions: D61, D63.

## Summary

A **capability** is the unit of extension: one versioned, typed interface to a platform service.
Core routes opaque bytes by capability id. Adding a capability never touches core, other apps, or other capabilities.

## Who does what

| Part | Owns | Survives |
|---|---|---|
| Runner (worker) | Shared state of one instance, its processes, worker resources, worker KV | A `latticed` restart |
| Deck (per device) | Every effect outside the deck UI on that machine: local port listeners, opening an IDE, clipboard, notifications, external URLs, saving a worker file to local disk, device KV | A deck restart. Never sent to the worker |
| Viewer (pure WASM) | Drawing, transient UI memory, and calls | Nothing |

1. A viewer has two outbound paths. `cx.app()` calls the runner's reducers: shared intent. `cx.call::<C>()` calls capability `C`.
2. The deck host proxies a worker-side capability call over the link. A deck-side capability runs locally.
3. An action that affects only this device never goes through the worker. One that affects all devices goes through the worker.

## Contract

Same pattern as app interfaces (D36):

```rust
#[lattice_cap::capability(id = "dev.lattice.fs", version = 1, sides = [runner, viewer])]
pub trait Fs {
    fn rename(&mut self, from: RelPath, to: RelPath, overwrite: bool) -> Result<(), FsError>;
    #[need] fn dir(path: RelPath) -> Got<Dir>;
}
#[derive(Permission)] pub enum FsPerm { Read(Scope), Write(Scope) }
```

The macro `#[capability]` (crate `lattice-cap`) generates:

| Output | Used as |
|---|---|
| Guest client | `cx.call::<Fs>().rename(..)` (viewer), `ctx.call::<Fs>().rename(..)` (runner) |
| Need builders | `n.add(Fs::dir(p))` |
| Typed env view | `env.get::<Fs>().dir(p) -> Got<&Dir>` |
| Host trait and dispatcher | Implemented by the host side (`FsWorker`) |
| Permission schema | Each permission field with display strings, so the deck renders the grants of any capability, known or not, in the install diff |

1. Each capability has its own call and need enums, append-only like app interfaces. No global enum lists capabilities.
2. `sides` is checked at compile time: a deck-only capability is not callable from `Ctx`. Core checks it again at runtime from the principal's part; a call from the wrong side fails with `cap.wrong_side`.
3. Env slices are `Synced` replicas. They reuse `lattice-state` deltas (06-apps.md › State).
4. Calls are fire and forget. A failure shows a host toast by default.
5. `.tagged(k)` opts in: the failure returns as `UiEvent::CapFailed{cap, tag, err}`. The capability's typed helper decodes `err`.
6. `Got<T>` is `Loading`, `Ready(T)`, or `Failed(CapError)`. A need declares `Got<Dir>`; reading the env gives `Got<&Dir>`. `CapError` is a platform error, or the capability's own error inside it.
7. `Got` is level-triggered. A `Failed` value recovers by itself when its cause goes away. `.view(f)` gives default loading and error views.

## Apps use it

```rust
// viewer
fn needs(&self, s: &State, n: &mut Needs) { n.add(Fs::dir(s.root())); n.add(DeckPorts::listeners()); }
fn render(&self, s: &State, env: &Env) -> ViewTree { env.get::<Fs>().dir(s.root()).view(|d| tree(d)) }
fn handle(&mut self, s: &State, env: &Env, ev: &UiEvent, cx: &mut Cx) {
    match ev { Rename(a, b) => cx.call::<Fs>().rename(a.clone(), b.clone(), false),
               Toggle(p) => cx.call::<DeckPorts>().toggle(*p),
               Pin(p) => cx.app().pin(*p), _ => {} } }
// runner
fn needs(&self, s: &State, n: &mut Needs) { n.add(Kv::prefix("pins")) }
fn pin(&mut self, ctx: &mut Ctx, s: &mut State, p: Pin) -> Result<(), E> { ctx.call::<Kv>().put(key(p.port), enc(&p)); Ok(()) }
```

## Host views

Host widgets for bytes that never enter WASM (05-deck.md › View-tree protocol).

1. Core knows only an opaque `HostView{cap, view: bytes}` node in the view tree.
2. Each capability contributes its host views through its deck host crate, which decodes `view` and draws it.

| View | Contributed by |
|---|---|
| `View::image`, `View::media(.., kind)`, `View::web_file` with `FileRef::latest(p)` | `caps/fs` deck crate ([../caps/fs.md](../caps/fs.md)) |
| `View::browser(port, path)` with `Port::Named("web") \| Port::Detected \| Port::Fwd(p)` | `caps/deck-ports` deck crate, through `DeckProxy` ([19-deck-proxy.md](19-deck-proxy.md)) |

3. TBD: how a `{secret.x}` in a browser `path` reaches the deck host. Candidate: a worker → deck call scoped to the viewing `iid`, answered only to a deck connection, never in state.

## Core ABI

Amends D43. Core adds exactly one effect and two inputs, once (06-apps.md › Runtimes and limits).

```rust
pub struct CapId(u16);   // instance-local index, mapped at load from the manifest
Effect::Cap { cap: CapId, call: Vec<u8>, tag: Option<u32> }
Input::CapEnv { cap: CapId, delta: Vec<u8> }
Input::CapFailed { cap: CapId, tag: u32, err: Vec<u8> }
trait CapHost { const ID: &'static str; const VERSION: u32;
    fn call(&mut self, who: Principal, call: &[u8]) -> Result<(), CapError>;
    fn need(&mut self, who: Principal, need: &[u8]) -> NeedHandle; }
```

1. Core checks only that the manifest declares the capability and the instance's grant set holds it (Grants).
2. Fine-grained scope checks live in the capability's host impl.
3. The host stamps `Principal`. A guest never sets it (Principals).
4. Viewer exports gain `lattice_needs`; `lattice_render` and `lattice_handle` take the env (06-apps.md › Runtimes and limits).
5. Process effects (`spawn`, `write`, `resize`, …) stay as they are in v1. TBD: migrate them to `dev.lattice.proc` later?

## Principals

Single owner of the principal model. Two kinds: **instance** (`iid`, with its part `runner | viewer`) and **device** (a NodeId). An ingress is a device with the ingress role.

| Connection from | May stamp | Never |
|---|---|---|
| A paired deck | An `iid` of an instance on this worker (part `viewer`), or its own device principal | Another device's principal |
| An ingress | Only its own device principal (ingress role) | An `iid`, any other device |
| The worker's own runners | An `iid` with part `runner`, stamped by the worker host | — |

1. The rule holds on every channel: `TunnelOpen`, `FsRead`, `FsWrite`, `Subscribe` to `prj/*`, capability calls and needs, and actions.
2. An `iid` must exist on the worker. Any paired deck may act for any `iid`: that is the existing trust model (03-identity-security.md › Access control).
3. A device principal must equal the connection's NodeId.
4. The worker drops a request whose principal breaks this table, before any host impl runs.

## Grants

1. The grant set (capabilities and scopes the user approved at install) travels in `create` and is stored in the instance `meta`.
2. The worker checks every call, need, and tunnel of an `iid` against the grant set in its `meta`.
3. TBD: re-grant and upgrade flow when a new package version asks for more?

## Manifest

```toml
runner = "none"                   # optional: viewer-only app
[caps."dev.lattice.fs"]
version = 1
read  = ["{project}"]
write = ["{project}"]
[caps."dev.lattice.deck.ports"]
version = 1
[ports.web]                       # the worker allocates a free port at create (D61)
[secrets.token]                   # 32 random bytes per instance (D61)
[[spawn]]
name = "server"
argv = ["jupyter", "lab", "--port={port.web}"]
env = { JUPYTER_TOKEN = "{secret.token}" }
```

1. Ids: `dev.lattice.<name>` for worker-side or two-sided capabilities, `dev.lattice.deck.<name>` for deck-only ones (owner decision).
2. `[caps.<id>]` names the version and the capability's own permission fields. The install permission diff shows them.
3. `{project}` is the root bound to the instance at `create` (specs/12-projects.md).
4. `[ports.<name>]`: at `create` the worker allocates a free TCP port and stores it in the instance `meta`. `ctx.port(name)` returns it.
5. `[secrets.<name>]`: at `create` the worker draws 32 random bytes and stores them in `meta`, never in state. A runner never reads one.
6. Spawn holes `{port.<name>}` and `{secret.<name>}` work in `argv` and in `env`. Nothing else expands besides `$SHELL` (D45, D61).
7. Prefer `env` for secrets. Any local user can read a process's `argv` through `ps`.
8. The permission for user-named secrets is renamed `named_secrets` (06-apps.md › Permissions), so `[secrets.*]` means instance secrets only.
9. `runner = "none"`: no worker `Store`. The instance still has an `iid` and a process-less journal, so `iid`, root, ports, and secrets survive a restart (06-apps.md › Instances).
10. TBD: secret text encoding (hex, base64url)? What if an allocated port is taken before the spawn binds it?

## Versioning and discovery

1. Nodes advertise `{id, versions}` of their capabilities in `Hello` (02-sync.md).
2. A missing capability or version fails install or `create` with `cap.unavailable`, shown in the UI.
3. New methods and needs are appended. A breaking change is a new major (`@2`); hosts may serve both.

## Determinism

1. Replay runs with an empty env. `on_env` is never called during replay.
2. State written in `on_env` must not be read by `start`, `on_output`, `on_exit`, or `on_gap`. Check: conformance test `replay_with_and_without_env_gives_equal_state`, which `lattice app test` runs for every app. It replays an instance with and without env and compares the state those hooks produce. A breach corrupts only that app's own state.
3. Runner `needs` must not read fields written by `on_env`. Check: TBD (lint or test name?).
4. The host reconciles runner `needs` after live commits only, and after `resumed`. Never during replay.
5. Capability results and env deltas are not journaled. After `resumed` the host reconciles `needs` again and `on_env` sees fresh values.
6. Viewer reconcile is bounded: at most 2 rounds of `needs` per input (proposed). Then the host stops and logs. Check: test `viewer_needs_reconcile_stops_after_two_rounds`.

## Add a capability

1. Write an api crate with `#[capability]`: methods, needs, permission enum, error enum.
2. Write the host impl or impls (worker, deck). Test them with the conformance suite against a `MemHost`.
3. Register them: `registry.add::<FsWorker>()` in `latticed` and/or the deck.
4. Write one doc, `docs/caps/<name>.md`, and add it to [../caps/README.md](../caps/README.md).

## Crates (proposal)

Single owner of the crate proposal for capabilities, tunnels, SSH, and ingress. It follows [BRICKIE.md](../../BRICKIE.md) and [.rules/architecture.md](../../.rules/architecture.md) › Map. It is a design draft: `brickie.toml` and `deny.toml` stay unchanged until the owner approves it (.rules/architecture.md › Brickie).

New L0 subsystem `caps` (tag `platform`), the seventh box at L0:

```
crates/caps/                              platform   typed capabilities: the core envelope and each capability
  core [lattice-cap]                      contract   CapId, envelope, Registry, CapHost, #[capability]
  fs/                                     composite  files of a project
    api [lattice-fs]                      contract   Fs trait, RelPath, Etag, FsOp, frames, MemFs, conformance suite
    worker [lattice-fs-worker]            adapter    LocalFs, confinement, shared watcher, watch streams, trash
    deck [lattice-fs-deck]                adapter    RemoteFs, FileRef cache, file host views
  kv/                                     composite  durable app data
    api [lattice-kv]                      contract   Kv and DeckKv traits
    worker [lattice-kv-worker]            host       worker KV store
    deck [lattice-kv-deck]                host       device KV store
  ports/                                  composite  ports of a project and per-deck forwards
    api [lattice-ports]                   contract   Ports trait
    worker [lattice-ports-worker]         adapter    LISTEN scanner
    deck-api [lattice-deck-ports]         contract   DeckPorts trait
    deck [lattice-deck-ports-deck]        adapter    listener engine, browser host view
  device/                                 composite  deck-only effects
    ide, clipboard, notify (api + deck each)
```

Elsewhere:

```
crates/net/tunnel [lattice-tunnel]        contract   Target, Listener trait, TunnelOpen, principal checks (sans-IO)
crates/net/ingress [lattice-ingress]      bin        ingress node: public TCP to tunnel streams
crates/worker/tunnel [lattice-worker-tunnel] adapter target dialers, splice
crates/worker/ssh [lattice-ssh]           adapter    wraps russh; SSH server behind Internal{ssh}
crates/deck/tunnel [lattice-deck-tunnel]  adapter    DeckTcp, DeckStdio, DeckProxy
```

1. Every capability composite has 3 or more children (BRICKIE.md rule 2). Two-crate capabilities are grouped: `ports` with `deck-ports`, and `ide`, `clipboard`, `notify` under `device`.
2. App WASM depends only on api crates with feature `guest`. `latticed` and the deck shell register the host crates (`registry.add::<FsWorker>()`).
3. Ingress is a binary in `net`, beside the relay, not its own subsystem: a one-crate composite breaks BRICKIE.md rule 2.

Roads for the design draft (each a `[[link]]` with its reason):

| From | To | Reason |
|---|---|---|
| `apps` | `caps` | The app SDK carries `Needs`, `Env`, `Cx`, and the `Cap` effect from `caps/core` |
| `caps` | `net` | `RemoteFs` and the listener engine send frames over transport and sync-proto contracts |
| `caps` | `common` | Synced env slices and data dirs |
| `worker`, `deck` | `caps` | Covered by the rule `tag:node` → `tag:platform` |

Proposed `deny.toml` `wrappers` entries (enforced by `cargo deny check bans`):

| Guarded crate | Wrappers |
|---|---|
| `notify`, `cap-std` | `lattice-fs-worker` |
| `russh` | `lattice-ssh` |
| `lattice-fs-worker`, `lattice-kv-worker`, `lattice-ports-worker`, `lattice-worker-tunnel`, `lattice-ssh` | `latticed` |
| `lattice-fs-deck`, `lattice-kv-deck`, `lattice-deck-ports-deck`, `lattice-deck-tunnel` | `lattice-deck` |

TBD: one crate per capability with `guest` and `host` features instead of api plus host crates, to keep the box count down?

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. A guest cannot set or forge its principal. Check: test `a_guest_cannot_forge_its_principal`.
2. A call to a capability the manifest does not declare, or the user did not grant, fails before the host impl runs. Check: test `an_undeclared_cap_call_never_reaches_its_host`.
3. Unknown capability ids and malformed call bytes never panic a host. Check: fuzz target `cap_envelope_decode`.
4. Determinism rules 2 and 6 above.
5. A call from the wrong side fails with `cap.wrong_side`, even if the guest bypasses the generated client. Check: test `a_cap_call_from_the_wrong_side_is_refused`.
6. An ingress connection cannot stamp an `iid` or another device. Check: test `an_ingress_connection_cannot_stamp_an_iid`.
7. Only params from `meta` reach `lattice_init`; secrets never reach a runner or any state. Check: test `secrets_never_reach_runner_or_state`.
8. A call outside the grant set in `meta` fails before the host impl runs. Check: test `a_call_outside_the_meta_grants_is_refused`.

TBD: add scope rows to `.rules/verification.md` before M5 code lands: capability core, fs confinement, tunnel principals, `DeckProxy`.
