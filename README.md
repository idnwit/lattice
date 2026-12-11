# Lattice

A peer-to-peer terminal for engineers who live in the shell.

- **Workers** run processes: shells, dev servers, coding agents.
- **Decks** show and steer them.
- Nodes talk end-to-end encrypted over QUIC, relay first, then direct.
- Features are WASM apps. Layouts are data.

> Early stage: specs lead, code follows. The repository is currently in a greenfield transport restart. The previous implementation is frozen in [`legacy/`](legacy/) as reference code and is not part of the Rust workspace.

## Current workspace

The active workspace contains the greenfield network transport skeleton under [`crates/net/`](crates/net/):

- raw datagram contract: `DatagramIo`
- peer datagram contract: `PeerLink`
- sans-IO relay, punching, Noise-boundary, and hybrid engines
- generic `link-hybrid` wiring
- UDP and deterministic loopback adapters
- a loopback relay/hybrid end-to-end wiring test

## Docs

| Area | Start here |
|---|---|
| Specs | [docs/specs/](docs/specs/) |
| Legacy design reference plus active greenfield notes | [docs/architecture/](docs/architecture/) |
| Design system | [docs/design-system/](docs/design-system/) |
| Working rules | [AGENTS.md](AGENTS.md), [.rules/](.rules/) |

## Contributing

PRs only, rebase merge, Conventional Commits on every commit. See [.rules/engineering.md](.rules/engineering.md).

```sh
git config core.hooksPath .githooks
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```
