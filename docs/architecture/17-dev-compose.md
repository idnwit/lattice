# 17 — Docker Compose development environment

Status: draft
Owns: the greenfield local development topology for the first PoC, including base image, pairing flow, and deck GUI capture.

Abstract: the first PoC runs relay, worker, and a Linux deck harness as Docker Compose services. Rust artifacts are built on the host into `target/`, and that directory is mounted into the services so iteration does not require rebuilding container images for every code change.

## Services

| Service | Role | Notes |
|---|---|---|
| `relay` | Untrusted relay node | Runs the relay binary with bounded local state |
| `worker` | Worker node | Runs the worker-side transport, RPC, sync, and app-runtime composition |
| `deck` | Linux deck harness | Runs deck pairing, transport, RPC, sync, UI shell, and app hosting. The UI is the GPUI deck `bins/deck` ([decisions.md](decisions.md), D67) |

## Filesystem layout

| Path | Meaning |
|---|---|
| host `target/` | Cargo build artifacts produced on the host |
| container `/target` | Read-only mount of host build artifacts |
| container `/var/lib/lattice` | Writable node data volume, not shared across nodes |

- DC-1: Containers do not share node data directories.
- DC-2: Build artifacts may be mounted read-only when executable permissions and dynamic dependencies are compatible.
- DC-3: The compose network models one untrusted relay and direct container reachability; NAT behavior is controlled by tests rather than implied by Docker networking.
- DC-4: GUI verification uses screenshot capture from the Linux deck harness when interactive inspection is unavailable.
- DC-5: Every service runs from host-built binaries under the read-only `/target` mount, and no image contains Lattice binaries.
- DC-6: Each service keeps its data dir on its own named volume at `/var/lib/lattice`, so a container restart keeps config, identity, stores, and logs.
- DC-7: Services use fixed IPv4 addresses on one compose network, because socket addresses and chains are IP literals (DCLI-1).

## Base image

- DC-8: The base image has the same glibc version as the host that built `target/`, so mounted binaries resolve their glibc symbols.
- DC-9: The reference build host is Ubuntu 24.04 with glibc 2.39, so the default base image is `ubuntu:24.04`.
- DC-10: A host on another distribution overrides the base image with its own distribution release, never with an older glibc.
- DC-11: The `deck` image adds the GPUI runtime libraries `libfontconfig1`, `libxkbcommon0`, and `libxkbcommon-x11-0`, plus `xvfb`, `libvulkan1`, and `mesa-vulkan-drivers` for DC-15 and DC-16.

## Service commands

| Service | Command | Log directory |
|---|---|---|
| `relay` | `lattice-relay --listen <relay ip>:<port> --log-dir /var/lib/lattice/logs` | explicit `--log-dir` (RB-3) |
| `worker` | `latticed --data-dir /var/lib/lattice run --bind <worker ip>:<port>` | `<data_dir>/logs/` (LG table) |
| `deck` | the GPUI deck under Xvfb, data dir `/var/lib/lattice` | `<data_dir>/logs/` (LG table) |

Rule ids RB, LD, and LG refer to [../specs/operations/04-relay.md](../specs/operations/04-relay.md), [../specs/operations/05-latticed.md](../specs/operations/05-latticed.md), and [../specs/operations/02-logs.md](../specs/operations/02-logs.md).

## Pairing inside compose

```mermaid
sequenceDiagram
    participant O as operator shell
    participant W as worker container
    participant D as deck container
    O->>W: lattice init --role worker --chain <direct> --chain <relayed>
    O->>D: lattice init --role deck
    O->>W: lattice pair
    W-->>O: worker payload
    O->>D: lattice pair add <worker payload>
    O->>D: lattice pair
    D-->>O: deck payload
    O->>W: lattice pair add <deck payload>
    O->>W: restart service
    O->>D: restart service
```

- DC-12: Pairing runs the `lattice` CLI inside each container through `docker compose exec`, against that container's data dir.
- DC-13: Both node services restart after pairing, because pins apply only at the next node start (PAIR-30).
- DC-14: `[relay] addr` of worker and deck names the `relay` service address (PAIR-36).
- DC-19: The worker advertises its direct chain `/ip4/<worker ip>/udp/<port>` and its relayed chain `/ip4/<relay ip>/udp/<port>/relay`.
- TBD: which command writes `[relay] addr` into a compose node's config? It waits on the `lattice config set` question of [../specs/core/07-pairing-config.md](../specs/core/07-pairing-config.md).

## Deck GUI capture

- DC-15: The `deck` service runs the GPUI deck under Xvfb on display `:99` with one 1280x800x24 screen, matching the deck's default window size.
- DC-16: Rendering uses Mesa lavapipe, the CPU Vulkan driver, so the deck needs no GPU in the container.
- DC-17: The Vulkan loader sees only the lavapipe ICD, so a host GPU driver never leaks into a capture.
- DC-18: Screenshots are PNG captures of the Xvfb root window, written to a host-mounted capture directory.

## Iteration loop

1. Build binaries on the host with Cargo.
2. Start or restart compose services.
3. Run pairing and end-to-end tests against the compose network.
4. Capture logs from each service's local structured log output.
5. Capture deck screenshots when verifying UI states.
