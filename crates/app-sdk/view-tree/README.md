# lattice-view-tree

Pure schema, validation, canonical postcard encoding, monospace cell model,
surface partition, and key-based reconciliation planning of Lattice view
trees. Implements `docs/specs/app_sdk/01-view-tree.md`,
`docs/specs/app_sdk/01-view-tree-encoding.md`,
`docs/specs/app_sdk/01-view-tree-v1.md`, and
`docs/specs/app_sdk/01-view-tree-surfaces.md`. The crate owns no rendering,
reconciliation baseline, focus, I/O, clocks, randomness, networking, or UI
toolkit.

## Shape and validation

[`ViewTree`] is the record `{ vocabulary_version, nodes }`; [`ViewNode`] is
`{ key, parent, widget }`. Widget and [`Tone`] variant indices are append-only:
v0 widgets are `column = 0`, `row = 1`, `text = 2`, `button = 3`, `input = 4`;
v1 appends `lines = 5`, `terminal = 6`, `host_view = 7`. Tones append `term =
2`, `dim = 3`, `accent = 4`, `base = 5`, `ansi(u8) = 6`, and `rgb = 7`.

Construction is unchecked. [`validate_tree`] enforces exactly one root,
non-empty bounded unique keys, parent references to earlier nodes,
column-or-row parents, depth, node count, string bounds, the serialized tree
byte bound, and the v1 widget rules. v1 records are [`Line`], [`Run`],
[`TerminalCursor`], [`CursorShape`], [`HostView`], and [`CellRange`] of the
`TerminalView` widget, which is `Terminal` plus a scroll position and a
selection. A version-0 tree carrying
a v1 widget or tone tag is rejected as [`ViewTreeError::Decode`]. A tree is
accepted or rejected as a whole; no partial tree is ever interpreted.

v1 validation enforces [`MAX_LINES`], nonempty bounded run text, valid cells,
exact run-text cell concatenation, reserved attribute bits
(`attrs & 0xF0 == 0`), adjacent-run style uniqueness, ANSI indexes `0..=15`,
no product `rgb` tone in `Text`, terminal geometry, cursor bounds,
`font_size` `8..=32`, and the `[a-z][a-z0-9_]*` host-view kind shape with
payload bounds. [`MAX_TREE_BYTES`] is `2_097_152`.

## Monospace cell model

[`cells`] segments text into extended grapheme clusters per UAX #29 Unicode
15.1, pinned by [`CELL_MODEL_UNICODE_VERSION`]. [`Cell`] holds one cluster and
its width. [`monospace_width`] sums cluster widths. A cluster is width 2 when
it contains an East Asian Width `W` or `F` scalar or a default emoji
presentation scalar, otherwise width 1. Control characters and other non-printable control properties fail with
[`ViewTreeError::ControlCharacter`], clusters over [`MAX_CELL_BYTES`] fail with
the `cell-bytes` bound, and isolated zero-width scalars are discarded when
segmenting arbitrary text. Run text must be nonempty and equal the exact
concatenation of its cells; leading or isolated zero-width scalars that would
be discarded make the run invalid. The Unicode tables live in the crate; no
external runtime dependency is used.

## Encoding and versions

[`encode_tree`] emits canonical postcard. [`decode_tree`] is the two-phase
wire boundary:

1. Bytes longer than [`MAX_TREE_BYTES`] are malformed.
2. Only the canonical postcard `u32` `vocabulary_version` prefix is decoded.
   If that prefix cannot decode canonically, the result is malformed.
3. The v1 host accepts versions `0` and `1`. Any other version is
   [`TreeDecode::Incompatible`]. The remaining bytes are never decoded or
   interpreted.
4. Accepted versions receive a complete canonical decode plus full validation
   and become [`TreeDecode::Accepted`]. Every other failure is
   [`TreeDecode::Malformed`].

Canonical decode re-encodes and requires byte equality, rejecting trailing
bytes, non-minimal varints, unknown enum tags, and tags outside the declared
version. `decode_tree` owns the acceptance range: versions `0` and `1` are
accepted, and other versions are incompatible before validation.
`validate_tree` enforces the version-0 subset rule (VE-36): a version-0 tree
carrying a v1 widget or tone tag is malformed. Version-0 bytes and fixtures
are unchanged. An incompatible tree tells the host to clear its reconciliation
baseline and render its outside-the-tree placeholder; a malformed tree
preserves the host's prior accepted baseline for rendering and blocks input
until the next accepted tree (IE-48). That baseline and input gate are host
state and deliberately do not live in this crate.

## Reconciliation plan

[`diff_trees`] compares an optional valid baseline with a valid new tree and
returns a deterministic [`DiffPlan`]. Both inputs are hard-preconditioned on
being version-0 or version-1 trees accepted through [`decode_tree`]:
`validate_tree` enforces the version-0 subset but does not decide the host
acceptance range. `None` means
the empty baseline used before the first accepted tree or after an incompatible
tree. The plan is a sequence of [`DiffOp`] values:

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
update in place, including `lines`, `terminal`, and a `host_view` payload
change. A `host_view` `kind` change recreates its subtree. Pure sibling
reordering produces only arrangement.

## Surfaces

[`surface_of`] and [`partition_surfaces`] implement the structural v1
surface registry, with the same accepted-version-0-or-1 precondition as
[`diff_trees`]. Nodes outside direct `@ext/` root children are main.
Recognized extension roots are `@ext/tools`, `@ext/workerpanel`,
`@ext/statusbar`, and `@ext/tray`. An unknown direct `@ext/` root is a
distinct [`Surface::UnknownExtension`] and renders nowhere, but it is still
partitioned outside main. Membership depends only on the ancestor direct
child of the root, never on widget kind.

## Errors

All validation and encoding failures are [`ViewTreeError`], with stable
machine-readable [`ViewTreeError::code`] values.
