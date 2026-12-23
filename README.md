# Lattice

A peer-to-peer terminal for engineers who live in the shell.

- **Workers** run processes: shells, dev servers, coding agents.
- **Decks** show and steer them.
- Nodes talk end-to-end encrypted over QUIC, relay first, then direct.
- Features are WASM apps. Layouts are data.

> Early stage: specs lead, code follows.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/idnwit/lattice/main/install.sh | sh
```

It asks what you want, shows a plan, and does the rest: download, services, app menu, and pairing. Nothing needs root.

| You want to | Choose | Then |
|---|---|---|
| Try it on one Linux computer | Everything | Open Lattice from your app menu |
| Work on a server from your laptop | Worker on the server, deck on the laptop | Run `lattice pair` on the server and paste what it prints into Add worker |
| Reach a machine behind a router | Also a relay, on a machine with a public address | Give its address when the script asks |

Run the same command again to update. Running terminals are kept, unless you agree to end them.

| | Deck | Worker | Relay |
|---|---|---|---|
| Linux x86_64 | yes | yes | yes |
| Linux arm64 | not yet | yes | yes |
| macOS, Apple silicon | yes | not yet | not yet |

### Relay with Docker

On a machine with a public address, with UDP port 7000 open:

```sh
docker run -d --name lattice-relay --restart unless-stopped -p 7000:7000/udp -p 7001:7001 ghcr.io/idnwit/lattice-relay:dev
```

When the install script asks for the relay on your other machines, answer `udp://<public address>:7000`. Open `http://<public address>:7001` to see the connected workers. Everyone who can reach that port sees their ids and addresses, so leave out `-p 7001:7001` to keep the page closed. The relay keeps nothing on disk and cannot read your sessions. To update, run `docker pull` on the image, then `docker rm -f lattice-relay` and the command above.

<details>
<summary>Without questions, more options, and uninstall</summary>

```sh
url=https://raw.githubusercontent.com/idnwit/lattice/main/install.sh
curl -fsSL $url | sh -s -- deck worker --yes                          # everything, no questions
curl -fsSL $url | sh -s -- worker --relay udp://203.0.113.7:7000      # a worker behind a relay
curl -fsSL $url | sh -s -- worker --version dev                       # the newest build of main
curl -fsSL $url | sh -s -- --help                                     # every option
curl -fsSL $url | sh -s -- uninstall                                  # keeps your configuration
```

The script offers `dev`, which follows every change on `main`, and the 10 newest versions. Every download is checked against its published checksum.

</details>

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
| Principles | [docs/PRINCIPLES.md](docs/PRINCIPLES.md) |
| Specs | [docs/specs/](docs/specs/) |
| Historical pre-greenfield design reference plus active greenfield notes | [docs/architecture/](docs/architecture/) |
| Design system | [docs/design-system/](docs/design-system/) |
| Working rules | [AGENTS.md](AGENTS.md), [.rules/](.rules/) |

## Contributing

PRs only, rebase merge, Conventional Commits on every commit. See [.rules/engineering.md](.rules/engineering.md).

```sh
git config core.hooksPath .githooks
cargo fmt --all --check
cargo gc clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo gc test --workspace --all-features --locked
```
