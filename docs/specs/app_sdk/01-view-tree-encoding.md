# View tree encoding

Status: draft
Owns: the canonical serialized schema of `ViewTree`, structural validation, tree bounds, vocabulary-version handling, and the reconciliation algorithm.

Abstract: this child of [01-view-tree.md](01-view-tree.md) defines the byte-exact encoding of one view tree, the validation every decoded tree passes, the vocabulary-version gate, and the shape-diff reconciliation algorithm. Canonical postcard follows RPC-35 of [../core/03-rpc.md](../core/03-rpc.md); append-only enum discipline follows [../core/04-sync-state.md](../core/04-sync-state.md). Version `0` covers exactly `Column`, `Row`, `Text`, `Button`, and `Input`; version `1` appends `Lines`, `Terminal`, and `HostView` per [01-view-tree-v1.md](01-view-tree-v1.md).

## Wire schema

- VE-1: A complete tree encoding uses canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- VE-2: A tree encodes as record `ViewTree { vocabulary_version: u32, nodes: seq<ViewNode> }` — normative byte-for-byte for independent implementations.
- VE-3: A node encodes as record `ViewNode { key: string, parent: option<string>, widget: Widget }` — normative byte-for-byte.
- VE-4: In version `0`, enum `Widget` encodes with exactly these variants in this order — `0 = column { gap: u32, grow: bool }`, `1 = row { gap: u32, grow: bool }`, `2 = text { text: string, tone: Tone }`, `3 = button { label: string, enabled: bool }`, `4 = input { placeholder: string, enabled: bool }` — normative byte-for-byte.
- VE-5: In version `0`, enum `Tone` encodes with exactly these variants in this order — `0 = default`, `1 = muted` — normative byte-for-byte.
- VE-6: Widget and tone enums are append-only per VT-10, and existing variant indices never change or recycle.

| Tone | Token role |
|---|---|
| `default` | `fg` |
| `muted` | `fg/muted` |

- VE-7: Token values for these roles live in `tokens.json` and never copy into this contract.

| `gap` value | Meaning |
|---|---|
| `0` | No gap |
| Positive ordinal `n` | The `n`th step of the ascending spacing scale, with `1` the smallest step |
| Ordinal past the scale end | The largest step |

- VE-8: Spacing token values are presentation-only and never affect tree identity or reconciliation.
- VE-9: `grow` makes a `Column` or `Row` claim leftover space along the main axis of its containing `Column` or `Row`.

## Structural validation
A decoded tree is valid only when all of these hold.

| Check | Rule |
|---|---|
| key shape | Every key is non-empty and at most `MAX_NODE_KEY_BYTES` |
| unique keys | No two nodes share a key |
| single root | Exactly one node has an absent `parent` |
| parent order | Every present `parent` names a node earlier in `nodes` order |
| container parents | Every node referenced as a parent is a `column` or `row` |
| depth | Root depth is 1, each child adds 1, and the maximum respects `MAX_TREE_DEPTH` |
| bounds | Every string, count, and byte total respects the constants table |
| v1 widgets | Each v1 widget obeys the validation and bounds table of [01-view-tree-v1.md](01-view-tree-v1.md) |

- VE-10: Complete-tree decode and validation failures after version acceptance make the tree malformed as a whole, and no partial tree is ever interpreted.
- VE-11: The host discards a malformed tree, preserves the last accepted tree and reconciliation baseline, and treats a viewer with no accepted tree as rendering an empty tree.
- VE-12: Tree validation never depends on surface membership, which stays structural per [01-view-tree-surfaces.md](01-view-tree-surfaces.md).

## Vocabulary version

Postcard cannot skip an unknown enum payload inside `seq<ViewNode>`, so per-node substitution is impossible in v0.

- VE-29: Tree input passes this two-phase gate before reconciliation.

| Phase | Host input handling |
|---|---|
| 1 | Enforce `MAX_TREE_BYTES`, then decode only the canonical postcard u32 `vocabulary_version` prefix |
| 2 | If the version is accepted, canonically decode and validate the complete tree before accepting it |

- VE-30: Input over `MAX_TREE_BYTES` or without a canonically decodable version prefix is malformed.
- VE-13: `vocabulary_version` names the widget vocabulary version, and defined versions are `0` and `1`.
- VE-14: v1 has no version negotiation handshake: the tree declares its version, and the host applies its own acceptance range.
- VE-15: A v0 host accepts exactly version `0`, and a v1 host accepts versions `0` and `1`.
- VE-16: An unknown widget or tone variant index inside an accepted version is a decode failure.
- VE-17: An unaccepted version classifies the tree as incompatible without interpreting the remaining bytes.
- VE-18: An incompatible tree renders one non-interactive placeholder outside tree reconciliation.
- VE-19: The host ignores every node of an incompatible tree, and the placeholder emits no input events.
- VE-20: An incompatible tree clears the reconciliation baseline, so the next accepted tree reconciles from empty.
- VE-21: Placeholder visual treatment is product UI outside this contract.
- VE-36: A version-0 tree containing a v1 widget or tone tag is malformed, and a version-1 tree uses the appended tags of [01-view-tree-v1.md](01-view-tree-v1.md).

## Reconciliation
Reconciliation diffs the current baseline against the new accepted tree by key.

| Diff result | Interpreter action |
|---|---|
| Key present now, absent before | Create element |
| Key absent now, present before | Destroy element with its subtree |
| Same key, different widget variant or parent | Recreate the subtree at that key |
| Same key, variant, and parent, changed properties | Update properties in place |
| Same key, variant, parent, and properties, changed sibling order | Rearrange without recreation |

- VE-31: Rows compose by precedence: a recreation at a key suppresses any separate in-place property update for that key; otherwise a property update and a sibling-order arrangement are independent and may both be emitted.
- VE-22: Recreation destroys the whole subtree at that key before descendant keys are compared, and no descendant element is adopted.
- VE-34: Only the outermost recreation root emits recreation, and descendant keys covered by it are not separately diffed.
- VE-35: A recreation also destroys every stale before-element whose key is reused inside its replacement subtree, including an incarnation outside the root's old subtree.
- VE-32: Every explicit destruction precedes every creation or recreation, and outermost covering destructions never overlap.
- VE-33: The destroy phase of a recreation is idempotent because an earlier covering destruction may already have removed its root.
- VE-23: A parent change always recreates rather than moving the existing element.
- VE-24: No v0 widget property forces recreation, and every property change of `column`, `row`, `text`, `button`, and `input` updates in place.
- VE-37: In version `1`, a `host_view` kind change recreates its subtree, and other v1 widget property changes update in place per [01-view-tree-v1.md](01-view-tree-v1.md).
- VE-25: Sibling order follows `nodes` list order, and reordering existing keys never recreates elements.
- VE-26: In-place updates preserve focus, selection, scroll, and text drafts per rule VT-8 of [01-view-tree.md](01-view-tree.md).
- VE-27: Key stability obligations of the viewer stay as ruled in VT-9 of [01-view-tree.md](01-view-tree.md).

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_TREE_NODES` | most nodes in one tree | 256 |
| `MAX_TREE_DEPTH` | deepest parent chain in one tree, root counting as depth 1 | 16 |
| `MAX_TREE_BYTES` | largest serialized tree in bytes | 2,097,152 |
| `MAX_NODE_KEY_BYTES` | largest node key in bytes | 64 |
| `MAX_TEXT_BYTES` | largest `text` content string in bytes | 8,192 |
| `MAX_WIDGET_PROP_BYTES` | largest other widget property string in bytes | 256 |

- VE-28: `MAX_NODE_KEY_BYTES` is at least 16 bytes so it covers `@ext/workerpanel`, the longest reserved surface key of [01-view-tree-surfaces.md](01-view-tree-surfaces.md).

## Not in v0
1. Accessibility labels/roles and host-view payload formats have no serialized fields or payload schemas in v0.
2. Focus/selection/scroll-restore requests have no normative serialized v0 schema.
3. Rich widgets beyond `Lines`, `Terminal`, and `HostView` — list, table, markdown, diff, toggle, chart, image, media, and browser — have no serialized variants in v0.

## Open questions

- TBD: how is leftover main-axis space distributed among several growing siblings?
- TBD: which deck component owns placeholder presentation, and what copy does it carry?
- TBD: do later versions add a real negotiation handshake, or does declaration plus incompatibility rendering remain sufficient?
