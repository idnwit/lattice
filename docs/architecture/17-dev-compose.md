# 17 — Docker Compose development environment

Status: draft
Owns: the greenfield local development topology for the first PoC.

Abstract: the first PoC runs relay, worker, and a Linux deck harness as Docker Compose services. Rust artifacts are built on the host into `target/`, and that directory is mounted into the services so iteration does not require rebuilding container images for every code change.

## Services

| Service | Role | Notes |
|---|---|---|
| `relay` | Untrusted relay node | Runs the relay binary with bounded local state |
| `worker` | Worker node | Runs the worker-side transport, RPC, sync, and app-runtime composition |
| `deck` | Linux deck harness | Runs deck pairing, transport, RPC, sync, UI shell, and app hosting. The target UI is the GPUI deck ([decisions.md](decisions.md), D67); the NSH `bins/deck` harness is temporary |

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
- TBD: which base image and GUI capture mechanism the Linux deck harness uses.
- TBD: which system packages and display server (X11, Wayland, or a virtual framebuffer) does the GPUI deck need in the container?

## Iteration loop

1. Build binaries on the host with Cargo.
2. Start or restart compose services.
3. Run pairing and end-to-end tests against the compose network.
4. Capture logs from each service's local structured log output.
5. Capture deck screenshots when verifying UI states.
