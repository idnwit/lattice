# 04 — Sync state model

Status: draft
Owns: the replicated state tree: node types, paths, delta ops, schema identity, canonical encoding, per-node bounds.

Abstract: this child of [04-sync-protocol.md](04-sync-protocol.md) defines what sync replicates: the node types, path addressing, typed delta ops, and their canonical encoding. Framing and transport follow [03-rpc.md](03-rpc.md). Exact postcard byte layout belongs to the implementation once contracts exist; this spec fixes semantics and variant-ordering principles only.

## Node types

Primitive types v1 are `number` (f64), `string`, `bool`, `null`, `list`, `map`, and `object`. `null` is a valid leaf anywhere a value is expected; optionality is absent fields or explicit `null` as the schema owner decides.

| Type | Delta ops | Index/key meaning | Invalid cases |
|---|---|---|---|
| number | `set(v)` | — | NaN payload → corruption → desync |
| string | `set(v)`, `insert(at, text)`, `delete(at, len)` | `at` = byte offset | offset off a UTF-8 char boundary or out of range → corruption → desync |
| list | `insert(idx, v)`, `remove(idx)`, `set(idx, v)` | `idx` = position after earlier ops in batch | out of range → corruption → desync |
| map | `set(key, v)`, `remove(key)` | `key` = dynamic key | removing an absent key is corruption → desync |
| object | `set(field, v)`, `clear(field)` | `field` = fixed schema field | unknown field or clearing a required field → corruption → desync |
| domain | one opaque patch payload | defined by the domain type | unknown type, bad version, or invalid patch → corruption → desync |

## Paths and ops

- SP-19: A delta op is a path from the tree root plus one typed op; apply walks the path and invokes the target node's op.
- SP-20: A path is an ordered list of tagged segments, each a `Key` string or an `Index` numeric list position.
- SP-21: A path segment resolving to no node (absent map key or out-of-range list index mid-path) is corruption → desync.
- SP-22: A type mismatch at a path, wrong segment kind for the node it descends into or wrong op for the target node, is corruption → desync.
- SP-23: By default each delta op addresses the deepest node that fully contains the change, because delta size is the bandwidth cost of sync.
- SP-24: A `set` replacing a larger subtree is the explicit exception to SP-23, valid only when that subtree is genuinely replaced wholesale.
- SP-25: Op payloads (`v` in `set`/`insert`) encode a complete subtree in the same serialized form as snapshot content.
- SP-26: A batch applies atomically: if any op is corrupt the whole batch is void, no partial application survives, and the replica desyncs.
- SP-27: Moving a subtree is `remove` plus `insert` in one batch, ordered by the batch rule; no dedicated move op exists in v1.
- SP-43: An empty path targets the root node.
- SP-44: An empty op batch is invalid; a replica receiving one treats it as corruption → desync.

## Replacement rules

- SP-45: A `set` or `insert` payload replaces its target wholesale; nothing of the old subtree survives.
- SP-46: In schema-free positions (root, list element, map value) a payload of any node type may replace any other type.
- SP-47: Object fields have schema-fixed types; a payload of the wrong type is corruption → desync.
- SP-48: Optional object fields are removed only by `clear(field)`; `set(field, null)` stores null and never removes.

## Domain types

- SP-38: A domain type has a versioned type name and exactly one owning app or capability spec.
- SP-39: A domain node is opaque to generic path resolution; a path may target it but never descends inside it.
- SP-40: The owner of a domain type defines its canonical snapshot encoding, patch encoding, pure apply, validation, and bounds.
- SP-41: Domain-type corruption, unsupported versions, unknown types, and bound violations are corruption → desync.
- SP-42: v1 has no domain-type version negotiation; an unsupported or unknown version follows SP-41 corruption → desync handling.
- SP-49: A domain node is replaced only wholesale by `set`, whose payload must validate as a snapshot encoding of a domain type.

## Encoding rules

- SP-50: Every wire enum is append-only: new variants append after all existing ones, and existing variant indices never change or recycle.
- SP-51: Map keys and object field names are strings; list positions are the only numeric path segments.
- SP-52: Encoding is canonical: equal states encode to identical bytes, and map entries encode in sorted key order.
- SP-53: Every string, key, list, map, and path respects the bounds of the constants table; a violating payload is corruption → desync.

## Schema identity

- SP-54: `hello` carries `schema_version`, a u32 naming the stream type's schema version as defined by the stream-owning spec.
- SP-55: `schema_version` is fixed for the channel lifetime; an owner not serving that version resets the channel.
- SP-56: A malformed postcard frame or unknown enum variant means an incompatible peer: the receiver resets the channel and never falls back to resync.
- SP-75: A stream-family schema may restrict legal values beyond primitive node types, and a violating value is corruption → desync.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_STRING_BYTES` | largest string node or op payload text | code const |
| `MAX_KEY_BYTES` | largest map key or object field name | code const |
| `MAX_LIST_LEN` | largest list node | code const |
| `MAX_MAP_LEN` | largest map node | code const |
| `MAX_PATH_DEPTH` | most segments in one op path | code const |
| `MAX_PATH_BYTES` | largest serialized op path | code const |

## Invariants

- INV-SP-1: Applying the same snapshot and delta sequence yields identical owner and replica state — proptest `apply_determinism`.
- INV-SP-2: Canonical encoding round-trips and equal states encode to equal bytes — proptest `canonical_encoding_roundtrip`.
- INV-SP-3: A corrupt op never partially applies — sans-IO test `batch_atomicity`.
