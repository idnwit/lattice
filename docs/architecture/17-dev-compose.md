# 17 — Docker Compose development environment

Status: draft
Owns: the greenfield local development topology for the first PoC, including base image, pairing flow, and deck GUI capture.

Abstract: the first PoC runs relay, worker, and a Linux deck harness as Docker Compose services. Rust artifacts are built on the host into `target/`, and that directory is mounted into the services so iteration does not require rebuilding container images for every code change.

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
- DC-10: The `deck` image adds the GPUI runtime libraries `libfontconfig1`, `libxkbcommon0`, and `libxkbcommon-x11-0`, plus `xvfb`, `libvulkan1`, and `mesa-vulkan-drivers` for DC-15 and DC-16.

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

## Smoke check

`docker/dev.sh smoke` proves a fresh stack starts, pairs, and stops cleanly.

1. Remove the previous stack and its volumes, then start all services.
2. Pair per the sequence above.
3. Wait at most `SMOKE_START_TIMEOUT` until the last start or stop line of the relay and latticed logs is a start line.
4. Stop the stack and require exit status zero for relay and worker (RB-15, LD-18).
5. Require the last start or stop line of the relay and latticed logs to be a stop line (LG-4); `latticed-proc.jsonl` is not gated (its background daemon stops with the worker container).
6. Remove the stack and its volumes.

| Constant | Meaning | Value |
|---|---|---|
| `SMOKE_START_TIMEOUT` | longest wait for the start log lines | code const |

- DC-24: The smoke check gates on relay and worker only and ignores `latticed-proc.jsonl`; deck checks are covered by the R6 GUI end-to-end tests.
- DC-29: The local Docker test setup builds the deck with `test-apps`, which embeds and offers `dev.lattice.sample`, while the shipping deck omits it (AP-2, AP-3).
- DC-28: The worker's last start line carries `relay: true`, proving DC-20 reached the node.

## Multi-node end-to-end check

`docker/e2e-multi.sh` runs the general two-relay, two-worker, two-deck compose topology (`docker/multi-compose.yaml`) on subnet `10.87.0.0/24`:

| Node | Address |
|---|---|
| `relay1`, `relay2` | `10.87.0.11:7000`, `10.87.0.12:7000` |
| `worker1`, `worker2` | `10.87.0.21:7100`, `10.87.0.22:7100` |
| `deck1`, `deck2` | `10.87.0.31`, `10.87.0.32` |

The script pairs `deck1` with `worker1` through `relay1` and `deck2` with `worker2` through `relay2`. Each worker advertises only its relayed chain, so both deck-worker sessions must traverse their relay. It waits for both decks to log `worker session bound`, both workers to log `deck connected` for their pinned deck, and both workers to start with `relay:true`; then it stops the stack, checks persisted relay/worker stop lines, and removes the stack and volumes.

## Deck GUI capture

- DC-15: The `deck` service runs the GPUI deck under Xvfb on display `:99` with one 1280x800x24 screen, matching the deck's default window size.
- DC-16: Rendering uses Mesa lavapipe, the CPU Vulkan driver, so the deck needs no GPU in the container.
- DC-17: The Vulkan loader sees only the lavapipe ICD, so a host GPU driver never leaks into a capture.
- DC-18: Screenshots are PNG captures of the Xvfb root window, written to a host-mounted capture directory.
- DC-25: Xvfb starts with the `deck` container, before DC-22 lets the deck start.
- TBD: which capture tool writes the DC-18 PNG, and does the `deck` image add it to the DC-10 packages?

## Iteration loop

1. Build the host binaries with Cargo: `cargo gc build --locked -p latticed -p latticed-proc -p lattice-relay -p lattice` and `cargo gc build --locked -p lattice-deck --features test-apps` (DC-29).
2. Start or restart compose services.
3. Run pairing and end-to-end tests against the compose network.
4. Capture logs from each service's local structured log output.
5. Capture deck screenshots when verifying UI states.
