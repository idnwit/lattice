# lattice-deck

GPUI deck binary ([D67](../../docs/architecture/decisions.md)). It runs the deck UI over one `lattice-node` with one connection per pinned worker: the project and session tree, session tabs, app picker, add-worker surface, and the WASM demo, terminal, and sample apps. Real viewer components run on the deck, state comes through sync replicas, and input travels as RPC intents.

## Wiring

| Module | Role |
|---|---|
| `main` | Arguments, the log lifecycle, the node, the GPUI application, and the main window, whose closing quits the deck |
| `error` | Stable exit classes: `deck.usage`, `deck.role`, `deck.bind`, `deck.window`, `deck.io`, and PAIR classes |
| `logging` | Local JSON-lines log under `<data_dir>/logs/lattice-deck.jsonl` (02-logs.md) |
| `startup` | Data dir (PAIR-15), every pinned worker from `config.toml`, and `--worker` selection |
| `io` | Narrow real-node boundary: pending pin installation and cancel through the node's pairing service, pin states, uplinks, shutdown |
| `host` | `DeckHost`: owns the deck-wide model/viewers and each worker's connection and session on the GPUI main thread; wires the add-worker, create-project, session-create, and app-picker paths |
| `uplink` | Dials, binds, and serves each worker connection; follows each worker's core status |
| `link` | Worker link presentation from the connection and `PeerStatus` (RC-20, RC-21, FB-27) |
| `fixtures` | Test only: fixture `/workspace` and `/projects` seeded into the test worker stores |
| `demo_worker` | Test only: the worker app runtime over an in-process pair or a loopback node |

1. Startup resolves the data dir, opens the deck log, reads the `config.toml`, and starts `lattice-node`. A valid config with zero pins starts with an empty rail and workspace; every pinned worker is bound independently. `--worker` selects the initially active pinned worker; the first pinned worker is active by default.
2. Each worker's uplink dials its peer through `NodeDialer`. The first connection creates that worker's `DeckSession` with `DeckSession::new`, replicating `/instances`, `/workspace`, and `/projects`; each later one rebuilds it with `DeckSession::rebind` (RC rebuild steps). The model and viewer sources stay deck-wide and shared.
3. After a close or an `Unreachable` dial, the uplink dials again at once. The transport owns the re-dial cadence (RL-15), and the dial waits for it (RL-27, RC-19); the deck has no timer of its own (RC-1).
4. The link follows the node's `PeerStatus`: state, path, and measured RTT while a connection is open; `offline` with the reliable error code when none is (RC-20, RC-21).
5. `DeckView` input goes through the `InputSink` to the session of its window's worker, which is the active worker in the main window, and viewer events route against that session's own worker; the reply carries the next frame. Session driver tasks run on GPUI's background executor.
6. One foreground task waits cancel-safely on every session's `DeckSession::ready` or an input kick, pumps all sessions, and pushes changed frames with `DeckView::set_frame`. Each uplink accepts the worker's calls and dispatches `pkg.get` to the embedded packages (PP-74).
7. Project creation submits through the dialog worker's session: `PlatformRpc::project_create` sends the canonical `{name, folder}` request, and the host polls one receiver per worker on the pump loop. `Ok` closes only that worker's dialog without adding a row (rows come only from confirmed `/projects`); a typed rejection reports its stable code; malformed, transport, closed-receiver, connection-close, core-link-loss, and rebind outcomes report the conservative `project.outcome_unknown`, and an unusable link reports `project.offline`. Rebind or connection loss drops that worker's in-flight receiver so pending never sticks, and logs carry only the worker id and stable code (PS-20..PS-36).
8. Session creation submits through the active worker's bound session: `DeckSession::start_session_create` sends canonical `{project, title: "Untitled"}` (interim title, PS-40) and the host polls one receiver per worker and project on the pump loop. `Ok` clears waiting without adding a row (the session row comes only from confirmed `/workspace`); typed `WorkspaceError` rejections map to the `session.*` codes of 07-projects.md; malformed, transport, closed-receiver, connection-close, core-link-loss, and rebind outcomes report `session.outcome_unknown`, and an unusable link reports `session.offline`. Logs carry only the worker id and stable code (PS-37..PS-49). Session and tab selection inputs update device-local model state and the workspace renders only the selected session's active tab (PS-50..PS-58).
9. The add-worker host path validates the pasted pair info, adds the pin to the running node through the node's `PairingHandle` without a restart, and dials the worker at once. The pin is pending and in memory only: `config.toml` is written when the worker first connects. Until the pin is paired a new worker is not in the rail or the bindings; its connection and followers wait in the one `PendingAdd`, and the session starts over that same connection. Paired closes the dialog, selects the worker, and shows `paired · <name>`. Expiry (`pair.timeout`, 60 s) or a failed write keeps the dialog open with the code, and a known worker stays as it was. Closing the dialog cancels the attempt; a pin already saved by then lists the worker. A relayed path is named after the relay in that worker's own address.
10. App-picker choices start `DeckSession::create_instance` on the picker's bound worker session and poll `create_state` on the pump loop. `Created` closes the picker, activates the created tab (AP-33), and forgets the terminal sequence; `Failed` keeps the picker open with the stable `app.*` code of 08-app-picker; an unusable link refuses with `app.offline`; malformed, transport, rebind, connection-close, and core-loss outcomes fail conservatively with `app.outcome_unknown` without retry. Host logs carry only the worker id and stable code (DK-23).
11. Each detached window (`docs/specs/ui/14-windows.md`) has its own `DeckView` over the one host. The model says which windows exist, and `host/windows.rs` opens and closes OS windows to match. A window the user closed, or one that did not open (logged as `deck.window`), brings its content back.

## Features

`test-apps` is an opt-in build feature for the local Docker test setup ([17-dev-compose.md](../../docs/architecture/17-dev-compose.md)). It also embeds the test-only `dev.lattice.sample` package for `pkg.get` provisioning and registers its empty-registry viewer schema. The sample is offered after the built-in terminal picker entry (AP-3). The default shipping build omits the feature and embeds the demo and built-in `dev.lattice.terminal` packages, offering the terminal entry in the picker (AP-2). The deck compiles the terminal viewer through the 1.1.0 path with manifest-derived grants and a cached settings snapshot, routes 1.2.0 viewers through the 1.2.0 world, and compiles 1.3.0 viewers through the async-capable engine with manifest-derived viewer grants (WA-36, WA-46). Viewer effects send to a bounded deck queue and are applied on the owner: clipboard writes use GPUI, while notifications and system opens spawn detached OS handlers, reaped by a background thread, without returning outcomes to the guest. The effect port has no instance/project binding context yet, so `open` accepts absolute URI targets only and rejects relative paths (EF-24).

```sh
cargo gc build --locked -p lattice-deck --features test-apps
```

The worker pulls the sample package from the deck's built-in inventory through the existing `pkg.get` flow; `latticed` embeds no sample package.

## Demo on the runtime

1. The deck embeds the demo and terminal packages and offers them through `pkg.inventory` (PP-12), again on every new connection.
2. The worker pulls them through `pkg.get` (PP-45, PP-74), verified (PP-14).
3. Reconciliation starts the demo as the worker singleton at its ID-36 `iid` (IM-34).
4. The deck selects the demo or terminal viewer by the record's canonical package id (PP-46); the terminal package registers its schema-version-1 `terminal_registry`.

## Test setup and limits

- The test worker seeds fixture `/workspace` and `/projects` stores; the deck ingests them only through its replicated streams.
- Worker-side pinning of the deck happens outside the deck through the CLI `lattice pair add`; it applies at the worker's next start (PAIR-30, PAIR-31).
- The deck holds the data dir lock and serves the control socket `node.sock`, which serves no request yet; a second deck on the data dir fails as `node.in_use`.

## Logs

The deck binary contract, startup order, exit classes, and log rules are owned by [docs/specs/operations/06-deck.md](../../docs/specs/operations/06-deck.md); the on-disk format is owned by [docs/specs/operations/02-logs.md](../../docs/specs/operations/02-logs.md). The deck writes its own structured log to `<data_dir>/logs/lattice-deck.jsonl`, or `<data_dir>/logs/lattice-deck.<n>.jsonl` after rotation, through `lattice-log` (LG-1 to LG-24). The log directory is created at start when absent; the directory is `0700` and every log file is `0600` (LG-2, LG-17). A symlinked, non-owner-only, or otherwise unusable log directory or any owned log file is a startup failure with the stable code `deck.io` (LG-3, LG-18, DK-8). Restarts append to the active file (LG-4).

Lines are JSON objects with `timestamp`, `level`, `target`, and `fields`, written at `INFO` and above by default (LG-5, LG-6, LG-8). Files rotate before passing 8 MiB, and at most 8 files per component are kept (LG-9 to LG-12, LG-24). A write failure after start is reported once on stderr and never stops the deck (LG-13; `lattice-log` tests cover the write-failure and guard-flush behavior).

Lifecycle, decision, and failure events carry stable codes only: config load and node start, worker dial failure, bind/rebind, connection close, add-worker validation, pin, project-create, session-create, and app-picker outcomes, and quit/shutdown. The log never carries the identity key or key material, pairing payload text (only the peer id it names), RPC payload bytes, or synchronized state values (LG-14, LG-16, LG-22). The guard is dropped after the GPUI application exits, flushing accepted lines; a node shutdown failure also writes `deck.io: <message>` to stderr (DK-13).

Failures write `<code>: <message>` and LF to stderr and exit nonzero: `node.in_use`, `deck.usage` (argument grammar or value errors, no data dir, unknown `--worker`), `deck.role`, `deck.bind`, `deck.window`, `deck.io`, or the pairing/config code (`config.parse`, `config.io`, `identity.*`) (DK-10, DK-11, DK-15, DK-21). `--help` / `-h` and `--version` / `-V` print usage or version output and exit zero (DK-21).

## Run and capture

```sh
cargo gc run -p lattice-deck --locked -- --data-dir ~/.lattice-deck
bins/deck/capture.sh .generated/deck-capture
```

The binary needs X11 or Wayland and a `config.toml`; a zero-pin config starts at the first-run add-worker state, while live views need a pinned worker serving the app runtime over `lattice-node`. Building it on Linux needs `libfontconfig1-dev`, `libxkbcommon-dev`, and `libxkbcommon-x11-dev`. `--data-dir` and `--bind` select the node; `--worker <peer-id>` takes a bare canonical peer id and selects the initially active pinned worker, and an unpinned value fails startup (all pinned workers are bound, and the first pinned worker in config order is active by default); the deck has no relay setting (PAIR-76); `--width` and `--height` select the initial window size.

The capture script runs the ignored `headless_capture` test. It renders the deck over the in-process demo worker offscreen through the `wgpu` headless renderer and needs a Vulkan driver, not a display. Mesa lavapipe works. The test writes the proof screenshots named in [docs/screenshots/README.md](../../docs/screenshots/README.md).

Changed shortcuts live in `<data_dir>/shortcuts.toml` (`docs/specs/ui/11-shortcuts.md`). The deck reads it once at start and replaces it atomically on each change. A file that did not load whole is first copied to `shortcuts.toml.bak`.

Changed app settings live in `<data_dir>/app-settings.toml` under the same rules, plus one: unknown keys stay (`docs/specs/ui/10-settings.md` › Storage). `host/settings.rs` resolves them against the embedded terminal package, hands the page and the scroll speed to the view, and pushes each change to every session.
