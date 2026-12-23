# 07 — Pairing

Status: draft
Owns: the peer payload format, its validation, the development pairing CLI contract, the live-application contract of a deck-side add, and the pairing error classes.

Abstract: pairing is how two nodes come to trust each other, composed from the identity of [01-connectivity.md](01-connectivity.md) and the pinning rules of [06-system-model.md](06-system-model.md). This spec owns the concrete artifacts: one versioned JSON peer payload, its validation, the minimal CLI shape for the proof-of-concept, and the live-application behavior of a pin added through deck product UX. The `config.toml` schema, data dir, and pin persistence live in [07-pairing-config.md](07-pairing-config.md). Product UX itself is not owned here.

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

## Development CLI

Minimal proof-of-concept shape; not the final product UX. The development CLI binary is `lattice`, whatever the crate or package name.

| Command | Effect |
|---|---|
| `lattice init --role worker\|deck [--chain chain]... [--name name]` | creates a minimal config when absent |
| `lattice pair` | prints the node's own payload as JSON text |
| `lattice pair add <json>` | validates the payload, pins the peer, persists per PAIR-18 of [07-pairing-config.md](07-pairing-config.md) |
| `lattice config set relay.addr <url\|none>` | sets or removes `[relay] addr` of an existing config |

- PAIR-27: `lattice pair` emits compact JSON in the fixed field order `version`, `peer_id`, optional `name`, `addresses`, followed by exactly one newline.
- PAIR-28: `lattice pair` embeds the local peer id into the configured bare chains to form the `peer_id@chain` address entries.
- PAIR-29: `lattice pair` on a worker emits at least one configured chain; on a deck it emits an empty `addresses` list.
- PAIR-30: `lattice pair add` writes the config atomically before any runtime effect, and a CLI-added pin applies at the next node start.
- PAIR-31: When the node may already be running, `lattice pair add` output warns that a restart is required; no live reload or control socket exists in the proof-of-concept CLI.
- PAIR-32: `lattice pair add` reports failures through stable error-code classes, one per failure.
- PAIR-33: `lattice init` creates the minimal config when absent, leaves an existing valid config unchanged, fails with `config.parse` for an existing invalid config, and worker init without at least one `--chain` fails with `config.parse` while writing nothing.
- PAIR-34: `lattice pair` uses optional `[node] name` as its payload name.
- PAIR-35: `lattice pair` and `lattice pair add` require an existing valid config, and a missing or unreadable config is `config.io`.
- PAIR-57: `lattice config set relay.addr` writes a PAIR-37 address atomically, needs an existing valid config, and applies at the next node start.
- PAIR-58: The value `none` removes the `[relay]` table.
- PAIR-59: `lattice init --name` sets `[node] name`, and an invalid name is `config.parse` and writes nothing.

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

## Live application on the deck

A pin added or replaced through deck product UX applies without a deck restart. The CLI restart behavior of PAIR-30 and PAIR-31 is unchanged and still governs every CLI add, including worker-side pinning of the deck.

- PAIR-49: A deck-side add validates the payload under the same rules as a CLI add.
- PAIR-50: A deck-side add writes the pin atomically per PAIR-18 of [07-pairing-config.md](07-pairing-config.md) before any runtime effect.
- PAIR-51: After the write succeeds, the deck installs the new or replacement pin and its addresses into its running node without a restart.
- PAIR-52: Live application covers only an added or replaced pin, and no other live configuration change exists.
- PAIR-53: A failed atomic write applies nothing and leaves the running node unchanged.
- PAIR-54: When PAIR-51 live installation rejects the pin, the deck atomically restores the configuration persisted before the PAIR-50 write and keeps its in-memory configuration aligned with it.
- PAIR-55: After a successful restoration, the deck reports the rejection code from the live-pin table and leaves its worker bindings and rail unchanged.
- PAIR-56: When the restoring write fails, the deck reports `config.io` and leaves the persisted pin for the next node start.

| Live-pin rejection code | Meaning |
|---|---|
| `link.invalid_peer` | the peer identity fails connectivity validity |
| `node.self_peer` | the pin names the local node |
| `node.live_pin_queue_full` | the node's bounded live-pin queue is full |
| `node.closed` | the node owner has shut down |

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_PAIR_PAYLOAD_BYTES` | largest accepted payload text | code const |

## Open questions

Deck paste-surface presentation questions belong to the UI layer.

- TBD: is pairing revocable per-node, or only by wiping paired state?
