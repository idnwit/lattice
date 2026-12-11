# 07 — Pairing

Status: draft
Owns: the peer payload format, validation, pinned-peer persistence, the minimal node configuration pairing needs, and the development pairing CLI contract.

Abstract: pairing is how two nodes come to trust each other, composed from the identity of [01-connectivity.md](01-connectivity.md) and the pinning rules of [06-system-model.md](06-system-model.md). This spec owns the concrete artifacts: one versioned JSON peer payload, its validation, the `config.toml` schema, and the minimal CLI shape for the proof-of-concept. Product UX beyond the CLI is not owned here.

```mermaid
flowchart LR
    payload["peer payload: version / peer_id / name / addresses"] --> validate["validate + dedupe"]
    validate --> pin["pin in config.toml before any packet flows"]
    pin --> dial["deck dials worker per 01/02"]
```

## Peer payload

One JSON object, carried as text through both manual copies of pairing.

| Field | Type | Required | Rule |
|---|---|---|---|
| `version` | number | yes | exactly `1` |
| `peer_id` | string | yes | text encoding of the connectivity `peer_id` per [01-connectivity.md](01-connectivity.md) |
| `name` | string | no | printable, at most 64 characters |
| `addresses` | list of strings | yes | each entry in `peer_id@chain` form per [01-connectivity.md](01-connectivity.md) |

- PAIR-1: The payload is a single JSON object whose serialized size is bounded by `MAX_PAIR_PAYLOAD_BYTES`.
- PAIR-2: `version` is exactly the JSON integer `1`; any other version is a `pair.version` error.
- PAIR-3: Unknown fields are ignored, never errors.
- PAIR-4: The `peer_id` must decode as a valid connectivity identity satisfying the CX-44 validity rules of [01-connectivity-control.md](01-connectivity-control.md); otherwise `pair.peer_id`.
- PAIR-5: Every address parses as `peer_id@chain`; a malformed entry is a `pair.address` error.
- PAIR-6: Every peer id embedded in `addresses` must equal the payload `peer_id`; otherwise `pair.peer_mismatch`.
- PAIR-7: Duplicate addresses are deduplicated after validation.
- PAIR-8: `lattice pair add` on a deck rejects a payload with an empty `addresses` list as `pair.no_addresses`, because the deck always dials the worker.
- PAIR-9: `lattice pair add` on a worker may accept an empty `addresses` list, because workers never dial decks; such a pin is inbound-only until authenticated connectivity learns a usable route.
- PAIR-10: An absent or empty `name` is valid; a `name` over 64 characters, containing control characters, or carrying leading or trailing whitespace is a `pair.json` failure and is rejected, never trimmed.
- PAIR-11: Text too malformed to parse as one bounded JSON object is a `pair.json` error.
- PAIR-12: A payload whose `peer_id` equals the local node's own peer id is rejected as `pair.self`.

## Node configuration

Minimal proof-of-concept `config.toml` surface; not a general configuration spec.

- PAIR-13: `[node] role` is exactly `"worker"` or `"deck"` and decides the node's role.
- PAIR-14: `[node] chains` is a list of at most `MAX_CONFIG_CHAINS` bare chains the node advertises, nonempty for a worker, and optional `[node] name` follows the `name` rules of PAIR-10.
- PAIR-15: The data dir is the global `--data-dir` when present, otherwise `$LATTICE_DATA_DIR`, otherwise `$XDG_DATA_HOME/lattice` or `~/.local/share/lattice` on Linux and `~/Library/Application Support/lattice` on macOS; the chosen path is the exact data directory.
- PAIR-16: A `config.toml` that fails to parse or violates this schema, including peer entries unusable for the local role, is a `config.parse` error and the node refuses to start.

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

```toml
[node]
role = "worker"
name = "work worker"
chains = ["chain", "…"]

[[peers]]
peer_id = "…"
name = "work laptop"
addresses = ["peer_id@chain", "…"]
```

## Development CLI

Minimal proof-of-concept shape; not the final product UX. The development CLI binary is `lattice`, whatever the crate or package name.

| Command | Effect |
|---|---|
| `lattice init --role worker\|deck [--chain chain]...` | creates a minimal config when absent |
| `lattice pair` | prints the node's own payload as JSON text |
| `lattice pair add <json>` | validates the payload, pins the peer, persists per PAIR-18 |

- PAIR-27: `lattice pair` emits compact JSON in the fixed field order `version`, `peer_id`, optional `name`, `addresses`, followed by exactly one newline.
- PAIR-28: `lattice pair` embeds the local peer id into the configured bare chains to form the `peer_id@chain` address entries.
- PAIR-29: `lattice pair` on a worker emits at least one configured chain; on a deck it emits an empty `addresses` list.
- PAIR-30: `lattice pair add` writes the config atomically before any runtime effect, and the pin applies at the next node start.
- PAIR-31: When the node may already be running, `lattice pair add` output warns that a restart is required; no live reload or control socket exists in the proof-of-concept.
- PAIR-32: `lattice pair add` reports failures through stable error-code classes, one per failure.
- PAIR-33: `lattice init` creates the minimal config when absent, leaves an existing valid config unchanged, fails with `config.parse` for an existing invalid config, and worker init without at least one `--chain` fails with `config.parse` while writing nothing.
- PAIR-34: `lattice pair` uses optional `[node] name` as its payload name.
- PAIR-35: `lattice pair` and `lattice pair add` require an existing valid config, and a missing or unreadable config is `config.io`.

| Error class | Meaning |
|---|---|
| `pair.json` | not one bounded JSON object, or bad field types or values |
| `pair.version` | `version` is not `1` |
| `pair.peer_id` | `peer_id` is not a valid connectivity identity |
| `pair.address` | an address entry is malformed |
| `pair.peer_mismatch` | an embedded address peer id differs from the payload `peer_id` |
| `pair.no_addresses` | a deck-side `pair add` payload carries no chains |
| `pair.self` | the payload names the local node's own peer id |
| `config.parse` | `config.toml` fails to parse or violates the schema |
| `config.duplicate` | a duplicate `peer_id` exists across pinned entries |
| `config.io` | reading or atomically writing `config.toml` failed |
| `identity.io` | reading or writing the identity key file failed |
| `identity.corrupt` | the identity key file is corrupt or malformed |

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_PAIR_PAYLOAD_BYTES` | largest accepted payload text | code const |
| `MAX_CONFIG_CHAINS` | largest advertised chain count in one configuration, keeping the rendered payload within `MAX_PAIR_PAYLOAD_BYTES` | code const |
| `IDENTITY_KEY_FILE` | filename of the owner-only identity key file | code const |

## Open questions

- TBD: how does the deck paste surface present validation errors — one or several? (post-PoC)
- TBD: is pairing revocable per-node, or only by wiping paired state?
- Post-PoC: live config reload may be added as a separate UX enhancement.
