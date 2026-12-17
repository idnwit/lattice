# 17 — Docker Compose development environment

Status: draft
Owns: the greenfield local development topology for the first PoC, including base image, pairing flow, and deck GUI capture.

Abstract: the compose stack is a manual agent UI lab: relay, worker, and a Linux GPUI deck under Xvfb as Docker Compose services. Rust artifacts are built on the host into `target/`, and that directory is mounted into the services so iteration does not require rebuilding container images for every code change. Automated tests live in Rust (`verification.md`); the lab is the optional final manual UI check where an agent sees and interacts with the deck when Docker is available.

## Services

| Service | Role | Notes |
|---|---|---|
| `relay` | Untrusted relay node | Runs the relay binary with bounded local state |
| `worker` | Worker node | Runs `latticed-proc serve` before `latticed` (LP-43) with the worker-side transport, RPC, sync, and app-runtime composition |
| `deck` | Linux deck harness | Runs deck pairing, transport, RPC, sync, UI shell, and app hosting. The UI is the GPUI deck `bins/deck` ([decisions.md](decisions.md), D67) |

## Filesystem layout

| Path | Meaning |
|---|---|
| host `target/` | Cargo build artifacts produced on the host |
| container `/target` | Read-only mount of host build artifacts |
| container `/var/lib/lattice` | Writable node data volume, not shared across nodes |
| container `/capture` | Writable deck screenshot directory, mounted from the host (DC-18) |

- DC-1: Containers do not share node data directories.
- DC-2: Build artifacts may be mounted read-only when executable permissions and dynamic dependencies are compatible.
- DC-3: The compose network models one untrusted relay and direct container reachability; NAT behavior is controlled by tests rather than implied by Docker networking.
- DC-4: GUI verification uses screenshot capture from the Linux deck harness when interactive inspection is unavailable.
- DC-5: Every service runs from host-built binaries under the read-only `/target` mount, and no image contains Lattice binaries.
- DC-6: Each service keeps its data dir on its own named volume at `/var/lib/lattice`, so a container restart keeps config, identity, stores, and logs.
- DC-7: Services use fixed IPv4 addresses on one compose network, because socket addresses and chains are IP literals (DCLI-1).

- DC-19: The host entry point `docker/dev.sh` owns every compose setting, such as addresses, ports, profile, and base image, as overridable environment defaults.

## Base image

- DC-8: The base image's glibc is at least the glibc of the host that built `target/`, so mounted binaries resolve their glibc symbols.
- DC-9: The base image is configurable, and any image whose glibc is at least the build host's satisfies DC-8.
- DC-10: The `deck` image adds the GPUI runtime libraries `libfontconfig1`, `libxkbcommon0`, and `libxkbcommon-x11-0`, plus `xvfb`, `libvulkan1`, and `mesa-vulkan-drivers` for DC-15 and DC-16, `xdotool`, `xclip`, and `scrot` for agent UI interaction and capture (DC-18, DC-30), and `x11vnc`, `novnc`, and `websockify` for browser remote control (DC-31).

## Service commands

| Service | Command | Log directory |
|---|---|---|
| `relay` | `lattice-relay --listen <relay ip>:<port> --log-dir /var/lib/lattice/logs` | explicit `--log-dir` (RB-3) |
| `worker` | `latticed-proc --data-dir /var/lib/lattice serve` then `latticed --data-dir /var/lib/lattice run --bind <worker ip>:<port>` | `<data_dir>/logs/` (LG table) |
| `deck` | `lattice-deck --data-dir /var/lib/lattice` under Xvfb | `<data_dir>/logs/` (LG table) |

The deck reads its relay from `[relay] addr` (DC-13) and dials every pinned worker, so it needs no other flag.

Rule ids RB, LD, and LG refer to [../specs/operations/04-relay.md](../specs/operations/04-relay.md), [../specs/operations/05-latticed.md](../specs/operations/05-latticed.md), and [../specs/operations/02-logs.md](../specs/operations/02-logs.md).

## Pairing inside compose

```mermaid
sequenceDiagram
    participant O as operator shell
    participant W as worker container
    participant D as deck container
    O->>W: lattice init --role worker --chain <direct> --chain <relayed>
    O->>D: lattice init --role deck
    O->>W: append [relay] addr
    O->>D: append [relay] addr
    O->>W: lattice pair
    W-->>O: worker payload
    O->>D: lattice pair add <worker payload>
    O->>D: lattice pair
    D-->>O: deck payload
    O->>W: lattice pair add <deck payload>
    O->>W: restart service
    O->>D: restart service
```

- DC-11: Pairing runs the `lattice` CLI inside each container through `docker compose exec`, against that container's data dir.
- DC-12: Both node services restart after CLI pairing, because CLI-added pins apply only at the next node start (PAIR-30). A deck-product add-worker applies its deck-side pin live without a deck restart per [PAIR-51](../specs/core/07-pairing.md) and [AW-9](../specs/ui/09-add-worker.md).
- DC-13: `[relay] addr` of worker and deck names the `relay` service address (PAIR-36).
- DC-14: The worker advertises its direct chain `/ip4/<worker ip>/udp/<port>` and its relayed chain `/ip4/<relay ip>/udp/<port>/relay`.
- DC-20: Until a CLI command writes `[relay] addr`, pairing appends the `[relay]` table right after `lattice init`.
- DC-21: That append replaces `config.toml` atomically by rename, like PAIR-18.
- DC-26: Later pairing commands keep the appended `[relay]` table (PAIR-42).
- DC-22: A node service starts its node only once its `config.toml` pins a peer, so pairing reaches a running container.
- DC-23: A pairing rerun keeps each node's identity and existing config (PAIR-33).
- DC-27: A pairing rerun re-pins each peer (PAIR-21).
- TBD: which CLI command replaces the DC-20 append? It waits on the `lattice config set` question of [../specs/core/07-pairing-config.md](../specs/core/07-pairing-config.md).

## Manual agent UI lab

Compose is a manual e2e lab for an agent, not a scripted test runner. Assertions, lifecycle checks, pairing/config logic, and fault scenarios stay in Rust tests (`verification.md`); shell commands below only start the stack and operate the UI.

1. Build host binaries per the iteration loop (DC-29), set `LATTICE_CAPTURE_DIR="$PWD/.generated/lab/<scenario>/ui"` before starting the stack (`up` or `lab`).
2. Pair once with `docker/dev.sh pair` (DC-11 to DC-14, DC-20 to DC-23); nodes restart with the pins applied. This shell helper is temporary until `lattice config set relay.addr` lands.
3. Interact and capture from the host through `docker/dev.sh`:
   - `focus` focuses the deck window; `key`/`type` focus it first because Xvfb has no window manager.
   - `screenshot [name]` writes `/capture/<name>.png` from the Xvfb root with `scrot` (`LATTICE_CAPTURE_DIR` is host-mounted; the mount is fixed when the stack starts); the agent reads the PNG directly.
   - `click <x> <y>`, `key <keys...>`, `type <text>` drive the deck via `xdotool` on display `:99`.
   - `clipboard <text>` sets the deck container clipboard via `xclip`; send the deck paste chord (`Super+V` or `Ctrl+Shift+V`, IN-3) with `key`.
   - `web` prints the browser remote-control URL (`http://127.0.0.1:6080/vnc.html?autoconnect=true&resize=scale` by default) for viewing and driving the deck in a host browser through the `--web` noVNC proxy (DC-31, DC-32).
4. Collect evidence under `.generated/lab/<scenario>/` (`ui/*.png`, `logs/*.jsonl` via `docker/dev.sh logs <service>`, and a short `result.txt` with scenario, commands, observed result). Clean scratch evidence when done per AGENTS.md.
5. Small scenarios only:
   - First-run/add-worker: `docker/dev.sh down -v` then `docker/dev.sh lab`. The lab initializes unpinned deck and worker configs (`init` + `[relay] addr`), starts the deck with zero peers, and shows the Add worker UI. For interactive pairing, read the worker payload with `docker/dev.sh compose exec -T worker lattice --data-dir /var/lib/lattice pair`, paste it into Add worker, then add the deck payload (`docker/dev.sh compose exec -T deck lattice --data-dir /var/lib/lattice pair`) to the worker via `pair add` and restart worker.
   - Demo/sample picker (`test-apps` build, DC-29), terminal pane input/output/resize/close, and one worker/relay restart reconnect view.

- DC-24: The compose lab is optional manual UI evidence when Docker is available and not a required CI lane; automated lifecycle, protocol, process, sync, and UI behavior tests are Rust tests per `verification.md`.
- DC-28: The worker's start line carries `relay: true`, and `worker session bound` / `deck connected` log lines give the agent a deterministic readiness signal before capturing.
- DC-29: The local Docker test setup builds the deck with `test-apps`, which embeds and offers `dev.lattice.sample`, while the shipping deck omits it (AP-2, AP-3).
- DC-30: Lab actions stay inside the deck container (no host X11 socket, no `NET_ADMIN`, no host credentials); the `/target` mount is read-only and each node keeps its own named data volume.
- DC-31: `lattice-node-entry --web` starts `x11vnc` on `127.0.0.1:5900` inside the deck container and serves noVNC through `websockify` on container port 6080; the browser connects to the already captured display `:99`, so remote control adds no host X11 access and no extra credentials.
- DC-32: `docker/dev.sh` publishes the noVNC port on host loopback only (`127.0.0.1:${LATTICE_WEB_PORT:-6080}` by default) and owns the overridable `LATTICE_WEB_BIND`/`LATTICE_WEB_PORT` settings; remote access tunnels to that loopback port rather than exposing the unauthenticated VNC proxy.

## Deck GUI capture

- DC-15: The `deck` service runs the GPUI deck under Xvfb on display `:99` with one 1280x800x24 screen, matching the deck's default window size.
- DC-16: Rendering uses Mesa lavapipe, the CPU Vulkan driver, so the deck needs no GPU in the container.
- DC-17: The Vulkan loader sees only the lavapipe ICD, so a host GPU driver never leaks into a capture.
- DC-18: Screenshots are PNG captures of the Xvfb root window written by `scrot`, stored on the host-mounted `/capture` directory.
- DC-25: Xvfb starts with the `deck` container, before DC-22 lets the deck start; with `LATTICE_ALLOW_UNPINNED=1` the lab skips the pin wait for first-run UI capture.

## Iteration loop

1. Build the host binaries with Cargo: `cargo gc build --locked -p latticed -p latticed-proc -p lattice-relay -p lattice` and `cargo gc build --locked -p lattice-deck --features test-apps` (DC-29).
2. Run the relevant Rust component/simulator tests first (`verification.md`); they are the automated gate.
3. Start or restart compose services for the manual UI scenario.
4. Pair when needed, capture screenshots and logs under `.generated/lab/<scenario>/`, and inspect them.
5. Remove the stack (`docker/dev.sh down -v`) and scratch evidence when done.
