# 07 — Pairing config

Status: draft
Owns: the node `config.toml` schema, the data dir, pinned-peer persistence, and the identity key file.

Abstract: this child of [07-pairing.md](07-pairing.md) owns the node configuration that pairing writes and every node reads at start. It defines the `config.toml` schema, data dir resolution, the atomic write rule, and the identity key file. Error classes are listed in the parent. Rule numbers continue the parent's sequence.

```mermaid
flowchart LR
    datadir["data dir (PAIR-15)"] --> config["config.toml: [node], [relay], [worker], [[peers]]"]
    datadir --> key["identity key file (PAIR-23)"]
    config --> start["node start: snapshot, never reload"]
```

## Node configuration

Minimal proof-of-concept `config.toml` surface; not a general configuration spec.

- PAIR-13: `[node] role` is exactly `"worker"` or `"deck"` and decides the node's role.
- PAIR-14: `[node] chains` is a list of at most `MAX_CONFIG_CHAINS` bare chains the node advertises, nonempty for a worker, and optional `[node] name` follows the `name` rules of PAIR-10.
- PAIR-15: The data dir is the global `--data-dir` when present, otherwise `$LATTICE_DATA_DIR`, otherwise `$XDG_DATA_HOME/lattice` or `~/.local/share/lattice` on Linux and `~/Library/Application Support/lattice` on macOS; the chosen path is the exact data directory.
- PAIR-16: A `config.toml` that fails to parse or violates this schema, including peer entries unusable for the local role, is a `config.parse` error and the node refuses to start.
- PAIR-36: The optional `[relay] addr` names the one relay endpoint of [01-connectivity-relay.md](01-connectivity-relay.md) that the node registers with.
- PAIR-37: `[relay] addr` is a string in the `udp://host:port` form, with a nonzero port.
- PAIR-38: A malformed `[relay] addr` is a `config.parse` error.
- PAIR-39: An absent `[relay]` table configures no relay endpoint, so CX-62 registration does not run.
- PAIR-40: `[relay] addr` is local transport configuration and never enters the peer payload or `[[peers]]` entries.
- PAIR-41: A node reads `[relay] addr` once at start, like every other config value (PAIR-30).

TBD: may `host` in `[relay] addr` be a DNS name, and if so, does the node resolve it once at start or on every registration retry?

## Worker project roots

- PAIR-43: The optional `[worker] project_roots` is a list of additional directory paths beneath which the worker allows project folders.
- PAIR-44: Every `project_roots` entry is a string holding an absolute path, and any other entry shape is a `config.parse` error.
- PAIR-45: The worker user's home directory is always a project root, and `project_roots` entries only add to it.
- PAIR-46: An entry equal to the home directory or to another entry adds no further root.
- PAIR-47: The `[worker]` table never enters the peer payload or `[[peers]]` entries, and a node reads it once at start like every other config value (PAIR-30).
- PAIR-48: A `[worker]` table in a deck-role config is a `config.parse` error.

## Pinning and persistence

- PAIR-17: A node pins the peer in `config.toml` before any packet flows to or from that peer.
- PAIR-18: Persisting the pin is atomic: the new `config.toml` is written to a temporary file in the same directory and renamed over the old one, fully written before the pin takes effect.
- PAIR-19: The pinned set lives in `config.toml` as `[[peers]]` entries, each carrying `peer_id`, optional `name`, and `addresses`.
- PAIR-20: A duplicate `peer_id` across entries is rejected when the config loads as `config.duplicate`.
- PAIR-21: Re-pairing an already pinned peer updates its `name` and `addresses` while preserving the pin.
- PAIR-22: The node's own private identity key is never stored in `config.toml`.
- PAIR-23: The private identity key lives in an owner-only key file in the node data dir; the exact filename is `IDENTITY_KEY_FILE`, a code const.
- PAIR-24: The identity key is created on first use with owner-only file permissions, and a Unix file with looser permissions is an `identity.io` failure.
- PAIR-25: A corrupt or malformed identity key fails explicitly as `identity.corrupt`; the node never silently regenerates it.
- PAIR-26: Runtime-learned chain updates never rewrite pinned entries; see [06-system-model.md](06-system-model.md) SM-30.
- PAIR-42: A pairing command that rewrites `config.toml` keeps its `[relay]` and `[worker]` tables unchanged.

```toml
[node]
role = "worker"
name = "work worker"
chains = ["chain", "…"]

[relay]
addr = "udp://host:port"

[worker]
project_roots = ["/abs/path", "…"]

[[peers]]
peer_id = "…"
name = "work laptop"
addresses = ["peer_id@chain", "…"]
```

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_CONFIG_CHAINS` | largest advertised chain count in one configuration, keeping the rendered payload within `MAX_PAIR_PAYLOAD_BYTES` | code const |
| `IDENTITY_KEY_FILE` | filename of the owner-only identity key file | code const |

## Open questions

- TBD: which command writes `[relay] addr`? The installer names `lattice config set`, but no pairing CLI rule defines it.
