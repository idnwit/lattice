# lattice-view-tree

Pure schema, validation, canonical postcard encoding, surface partition, and
key-based reconciliation planning of Lattice view trees. Implements
`docs/specs/app_sdk/01-view-tree-encoding.md` and
`docs/specs/app_sdk/01-view-tree-surfaces.md`. The crate owns no rendering,
reconciliation baseline, focus, I/O, clocks, randomness, networking, or UI
toolkit.

## Shape and validation

[`ViewTree`] is the record `{ vocabulary_version, nodes }`; [`ViewNode`] is
`{ key, parent, widget }`. [`Widget`] variant indices are fixed: `column =
0`, `row = 1`, `text = 2`, `button = 3`, and `input = 4`. [`Tone`] indices
are `default = 0` and `muted = 1`.

Construction is unchecked. [`validate_tree`] enforces exactly one root,
non-empty bounded unique keys, parent references to earlier nodes,
column-or-row parents, depth, node count, string bounds, and the serialized
tree byte bound. A tree is accepted or rejected as a whole; no partial tree
is ever interpreted.

## Encoding and versions

[`encode_tree`] emits canonical postcard. [`decode_tree`] is the two-phase
wire boundary:

1. Bytes longer than [`MAX_TREE_BYTES`] are malformed.
2. Only the canonical postcard `u32` `vocabulary_version` prefix is decoded.
   If that prefix cannot decode canonically, the result is malformed.
3. Any version other than `0` is [`TreeDecode::Incompatible`]. The remaining
   bytes are never decoded or interpreted.
4. Version `0` receives a complete canonical decode plus full validation and
   becomes [`TreeDecode::Accepted`]. Every other failure is
   [`TreeDecode::Malformed`].

Canonical decode re-encodes and requires byte equality, rejecting trailing
bytes and non-minimal varints. An incompatible tree tells the host to clear
its reconciliation baseline and render its outside-the-tree placeholder; a
malformed tree preserves the host's prior accepted baseline. That baseline is
host state and deliberately does not live in this crate.

## Reconciliation plan

[`diff_trees`] compares an optional valid baseline with a valid new tree and
returns a deterministic [`DiffPlan`]. Both inputs are hard-preconditioned on
being version-`0` trees accepted through [`decode_tree`]: structural
validation alone does not enforce vocabulary acceptance, and validation in
this crate never re-checks the vocabulary version. `None` means the empty
baseline used before the first accepted tree or after an incompatible tree.
The plan is a sequence of [`DiffOp`] values:

- `DestroySubtree`: destroy the element at `key` and every descendant. The
  operation is idempotent because an ancestor operation may already have
  removed it.
- `CreateNode`: create exactly this one node beneath its parent. Initial
  sibling position is insignificant because arrangement operations follow.
- `RecreateSubtree`: destroy the current element at `key` and every
  descendant, then create the complete supplied subtree fresh beneath the
  after-tree parent. The destroy phase is idempotent: the keyed root may
  already be absent because an earlier outermost `DestroySubtree` covered
  it. Descendant elements are never adopted, even when their keys, parents,
  and properties are unchanged.
- `UpdateNode`: replace same-variant properties in place, preserving element
  identity and host state such as focus, selection, scroll, and text drafts.
- `ArrangeChildren`: arrange the parent's direct children in exactly the
  supplied key order, without recreating them.

Operations are already in a valid application order: outermost destructions,
node creation/recreation/update in after-tree parent-before-child order, then
arrangements. Nodes inside a recreated subtree are omitted from individual
operations because `RecreateSubtree` covers them completely. Parent changes
and widget-variant changes always recreate. Same-variant property changes
update in place. Pure sibling reordering produces only arrangement.

## Surfaces

[`surface_of`] and [`partition_surfaces`] implement the structural v1
surface registry, with the same accepted-version-`0` precondition as
[`diff_trees`]. Nodes outside direct `@ext/` root children are main.
Recognized extension roots are `@ext/tools`, `@ext/workerpanel`,
`@ext/statusbar`, and `@ext/tray`. An unknown direct `@ext/` root is a
distinct [`Surface::UnknownExtension`] and renders nowhere, but it is still
partitioned outside main. Membership depends only on the ancestor direct
child of the root, never on widget kind.

## Errors

All validation and encoding failures are [`ViewTreeError`], with stable
machine-readable [`ViewTreeError::code`] values.
