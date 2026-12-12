# 04 — Sync state model

Status: draft
Owns: the replicated state tree: node types, paths, delta ops, schema identity, canonical encoding, per-node bounds.

Abstract: this child of [04-sync-protocol.md](04-sync-protocol.md) defines what sync replicates: the node types, path addressing, typed delta ops, and their canonical encoding. Framing and transport follow [03-rpc.md](03-rpc.md). Enum variant orders are normative byte-for-byte; field widths follow postcard per [03-rpc.md](03-rpc.md).

## Node types

Primitive types v1 are `number` (f64), `string`, `bool`, `null`, `list`, `map`, and `object`. `null` is an ordinary data node: a valid leaf in schema-free positions, never a synonym for absence.

| Type | Delta ops | Index/key meaning | Invalid cases |
|---|---|---|---|
| number | `set(v)` | — | NaN payload → corruption → desync |
| string | `set(v)`, `insert(at, text)`, `delete(at, len)` | `at` = byte offset, `len` = byte count | offset or end of the deleted range off a UTF-8 char boundary or out of range → corruption → desync |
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
- SP-89: An object field name is a valid `Key` path segment, so path descent into an object field and `object_set`/`object_clear` at the object node are both legal deterministic addressing forms.

## Replacement rules

- SP-45: A `set` or `insert` payload replaces its target wholesale; nothing of the old subtree survives.
- SP-46: In schema-free positions (root, list element, map value) a payload of any node type may replace any other type.
- SP-47: Object fields have schema-fixed types; a payload of the wrong type is corruption → desync.
- SP-48: Optional object fields are absent-only optional: a present field must match its exact declared primitive kind, so `set(field, null)` is corruption → desync unless the declared kind itself is `null`, and only `clear(field)` removes an optional field.

## Domain types

- SP-38: A domain type has a versioned type name and exactly one owning app or capability spec.
- SP-39: A domain node is opaque to generic path resolution; a path may target it but never descends inside it.
- SP-40: The owner of a domain type defines its canonical snapshot encoding, patch encoding, pure apply, validation, and bounds.
- SP-41: Domain-type corruption, unsupported versions, unknown types, and bound violations are corruption → desync.
- SP-42: v1 has no domain-type version negotiation; an unsupported or unknown version follows SP-41 corruption → desync handling.
- SP-49: Wholesale replacement of a domain node follows ordinary position rules: in schema-free positions any valid node kind — including `null`, primitives, or another registered domain type and version — may replace it, while object-field positions keep their declared primitive-kind constraint (SP-90), `domain_patch` remains the only partial mutation of a domain node, and stricter continuity or identity policy belongs to stream-family validation (SP-116).
- SP-92: The platform imposes no generic byte bound on domain snapshots or patches; the owning type's validation and pure apply are the only payload checks.
- SP-93: A batch commits only when the resulting tree passes full validation against schema and bounds; apply never commits a tree a snapshot decode would reject.

## Encoding rules

- SP-50: Every wire enum is append-only: new variants append after all existing ones, and existing variant indices never change or recycle.
- SP-51: Map keys and object field names are strings; list positions are the only numeric path segments.
- SP-52: Encoding is canonical: equal states encode to identical bytes, and map entries encode in sorted key order.
- SP-53: Every string, key, type name, list, map, and path respects the bounds of the constants table; a violating payload is corruption → desync.
- SP-94: Object and domain type names are schema identifiers, not user data, so they carry their own `MAX_TYPE_NAME_BYTES` bound distinct from map keys and object field names.
- SP-91: A node tree is at most `MAX_NODE_DEPTH` deep and at most `MAX_NODES` nodes in total, decode rejects a deeper tree before recursing into it, and a violating payload is corruption → desync.
- SP-76: NaN is never valid in a number node or payload, and an owner producing one is an owner bug while a received NaN is corruption → desync.
- SP-77: In-memory number equality is equality of the IEEE-754 bit pattern after canonicalizing `-0.0` to `+0.0` at the decode and validation boundary.
- SP-78: A number encodes as its canonical little-endian IEEE-754 bits with `-0.0` always emitted as `+0.0`, so a wire encoding carrying `-0.0` is non-canonical and rejected as corruption → desync, and equal numbers encode to identical bytes.
- SP-79: Enum `Node` encodes with exactly these variants in this order — `0 = null`, `1 = bool(bool)`, `2 = number(f64)`, `3 = string(string)`, `4 = list(seq)`, `5 = map(map)`, `6 = object { type_name: string, fields: map }`, `7 = domain { type_name: string, version: u32, payload: bytes }` — normative byte-for-byte for independent implementations.
- SP-80: Enum `Segment` encodes with exactly these variants in this order — `0 = key(string)`, `1 = index(u32)` — normative byte-for-byte.
- SP-81: Enum `Op` encodes with exactly these variants in this order — `0 = set(node)`, `1 = insert_text { at: u32, text: string }`, `2 = delete_text { at: u32, len: u32 }`, `3 = list_insert { idx: u32, node: node }`, `4 = list_remove { idx: u32 }`, `5 = list_set { idx: u32, node: node }`, `6 = map_set { key: string, node: node }`, `7 = map_remove { key: string }`, `8 = object_set { field: string, node: node }`, `9 = object_clear { field: string }`, `10 = domain_patch { payload: bytes }` — normative byte-for-byte.
- SP-82: A delta op on the wire is the tuple `(path, op)` with `path` a sequence of `Segment`, and a batch is a sequence of delta ops.

## Schema identity

- SP-54: `hello` carries `schema_version`, a u32 naming the stream type's schema version as defined by the stream-owning spec.
- SP-55: `schema_version` is fixed for the channel lifetime; an owner not serving that version resets the channel.
- SP-56: A malformed postcard frame or unknown enum variant means an incompatible peer: the receiver resets the channel and never falls back to resync.
- SP-75: A stream-family schema may restrict legal values beyond primitive node types through whole-tree validation (SP-116), and a violating value is corruption → desync.
- SP-90: v1 object field types constrain only the primitive node-kind taxonomy; they never pin an object's type name or a domain type and version.

## Stream-family validation

- SP-116: A stream family is the set of stream names whose versioned root schema is owned by one spec.
- SP-118: The stream family's schema registry maps each served `schema_version` to at most one whole-tree validator.
- SP-119: `hello.schema_version` selects the registered validator, when present, for the channel lifetime per SP-55.
- SP-120: A whole-tree validator is a pure deterministic function of the complete state tree and never reads mutable external state.
- SP-121: The validator runs after snapshot decode and atomic batch application, never on intermediate batch states or embedded payload subtrees.
- SP-122: Validator rejection is corruption → desync.
- SP-117: The whole-tree validator may express cross-node invariants; its scan is bounded by the tree bounds of SP-91 because it runs only on trees that already passed structural validation.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_STRING_BYTES` | largest string node or op payload text | code const |
| `MAX_KEY_BYTES` | largest map key or object field name | code const |
| `MAX_TYPE_NAME_BYTES` | largest object or domain type name | code const |
| `MAX_LIST_LEN` | largest list node | code const |
| `MAX_MAP_LEN` | largest map node | code const |
| `MAX_PATH_DEPTH` | most segments in one op path | code const |
| `MAX_PATH_BYTES` | largest serialized op path | code const |
| `MAX_NODE_DEPTH` | deepest nesting of one node tree | code const |
| `MAX_NODES` | most nodes in one node tree in total | code const |

## Invariants

- INV-SP-1: Applying the same snapshot and delta sequence yields identical owner and replica state — proptest `apply_determinism`.
- INV-SP-2: Canonical encoding round-trips and equal states encode to equal bytes — proptest `canonical_encoding_roundtrip`.
- INV-SP-3: A corrupt op never partially applies — sans-IO test `batch_atomicity`.
