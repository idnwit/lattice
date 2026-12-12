# lattice-sync-state

Pure replicated state tree of the Lattice sync platform: node types, paths,
typed delta ops, atomic batch apply, validation, bounds, and canonical
postcard encoding. Implements
`docs/specs/core/04-sync-state.md`; it owns no I/O, no storage, and no
wire envelope (that is `lattice-sync-wire`).

## Quick start

```rust
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Registry, apply_batch};

let registry = Registry::new();
let mut state = Node::Map(Default::default());
let op = DeltaOp::new(Path::root(), Op::map_set("title", Node::string("hello")));
let batch = Batch::new(vec![op]);
apply_batch(&mut state, &batch, &registry).expect("map positions are schema-free");
```

Encoding and decoding go through the canonical codec:

```rust
use lattice_sync_state::{Node, Registry, decode_node, encode_node};

let node = Node::string("canonical");
let bytes = encode_node(&node);
let back = decode_node(&bytes, &Registry::new()).expect("encoding round-trips");
assert_eq!(back, node);
```

## Design

- [`Node`] is the tree: primitives, `list`, `map`, schema-fixed `object`,
  and opaque versioned `domain` nodes.
- [`Number`] is an invariant type: NaN is rejected and `-0.0` canonicalizes
  to `+0.0` at construction, so equality is bit equality (SP-76..SP-78).
- [`Batch`] application is atomic (SP-26): ops apply to a clone of the
  state and commit only when every op succeeds and the resulting tree
  passes full validation (SP-93), so no batch can commit a tree a snapshot
  decode would reject.
- [`Registry`] carries the stream family's object schemas and domain types;
  schema-free positions (root, list element, map value) accept any node.
  [`ObjectSchema::fields`] is the single source of truth for a schema's
  shape; both schema traits are `Send + Sync` because registries live in
  engines driven across threads and tasks.
- Bounds are the constants of the spec: `MAX_STRING_BYTES`,
  `MAX_KEY_BYTES`, `MAX_TYPE_NAME_BYTES` (object and domain type names,
  distinct from keys, SP-94), `MAX_LIST_LEN`, `MAX_MAP_LEN`,
  `MAX_PATH_DEPTH`, `MAX_PATH_BYTES`, `MAX_NODE_DEPTH`, `MAX_NODES`, and
  `MAX_BATCH_OPS`.
- Domain snapshots and patches carry no platform-wide byte bound (SP-92):
  the owning [`DomainType`]'s `validate` and `apply_patch` are the only
  payload checks, and patch outputs never bypass `validate`.
- Canonical decode re-encodes and compares bytes, rejecting non-canonical
  input such as unsorted map keys or trailing garbage (SP-52).
- Decode is depth-guarded (SP-91): nesting past `MAX_NODE_DEPTH` fails
  inside serde before recursion nears the stack, and validation enforces
  the depth and total node count bounds.

`Node` is a plain data tree: construction is unchecked, and every wire or
apply entry point validates. `Number` is the exception with private state,
because canonical equality must hold for every value in memory.

## Errors

All failures are [`SyncStateError`]; every variant is corruption → desync in
the sense of `docs/specs/core/04-sync-protocol.md` and carries a stable
`code()`.
