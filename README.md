# Lattice

A peer-to-peer terminal for engineers who live in the shell.

- **Workers** run processes: shells, dev servers, coding agents.
- **Decks** show and steer them.
- Nodes talk end-to-end encrypted over QUIC, relay first, then direct.
- Features are WASM apps. Layouts are data.

> Early stage: specs lead, code follows. The previous implementation is frozen in [`legacy/`](legacy/) as reference code and is not part of the Rust workspace.

## Current workspace

The active workspace contains the greenfield implementation across:

- [`crates/net/`](crates/net/) — transport contracts, sans-IO engines, relay, RPC, and UDP/QUIC/hybrid adapters
- [`crates/sync/`](crates/sync/) — typed state tree, wire codec, owner, replica, and channel bindings
- [`crates/app-sdk/`](crates/app-sdk/) and [`crates/apps/`](crates/apps/) — app contracts, WASM runtime, and demo and sample packages
- [`crates/hosts/`](crates/hosts/) — node runtime, app runtime/host/service, deck model/session/bridge/GPUI, and package cache/service
- [`crates/pairing/`](crates/pairing/) and [`crates/log/`](crates/log/) — pairing/config/identity and local structured logging
- [`bins/`](bins/) — `lattice` development CLI, `lattice-relay`, `latticed` worker daemon, and `lattice-deck` GPUI deck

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
