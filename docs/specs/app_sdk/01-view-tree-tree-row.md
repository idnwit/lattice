# View tree `TreeRow` widget

Status: draft
Owns: the additive `TreeRow` widget and `TreeRowKind` enum schemas, validation bounds, surface allowance, and input semantics.

Abstract: this child of [01-view-tree.md](01-view-tree.md) appends `TreeRow` at variant index `8` of `Widget` in vocabulary version `1` for native file-tree rendering. Existing v0 and v1 widget indices, tone indices, and packages remain unchanged.

## Wire schema

- VT-55: `Widget` appends `8 = tree_row` after `7 = host_view` without changing any earlier variant index.
- VT-56: `TreeRow` is accepted only in vocabulary version `1` or later, and a version-0 tree carrying `TreeRow` is malformed per VE-36.

```text
Widget v1 appends:
8 = tree_row { label: string, depth: u8, kind: TreeRowKind, selected: bool, dirty: bool, enabled: bool }
TreeRowKind = 0 = dir { expanded: bool } | 1 = file | 2 = symlink
```

## Validation and bounds

| Field | Rule |
|---|---|
| `label` | `label.len() <= MAX_WIDGET_PROP_BYTES` |
| `depth` | `depth <= MAX_TREE_DEPTH` (16) |
| `kind` | `Dir { expanded }`, `File`, or `Symlink` |
| `selected` | Row selected highlight state |
| `dirty` | Row modified/dirty state (`●` marker only) |
| `enabled` | Whether activation emits `InputEvent::Press` |

- VT-57: `TreeRow` obeys generic tree bounds of [01-view-tree-encoding.md](01-view-tree-encoding.md) and is always a leaf node.
- VT-58: Same key, variant, and parent with changed `TreeRow` properties updates in place without recreating the element.

## Surfaces and input

- VT-59: `TreeRow` is permitted in `main`, `tools`, and `workerpanel` surfaces and rejected in `statusbar` and `tray` fragments.
- VT-60: Activating an enabled `TreeRow` emits `InputEvent::Press` keyed to that node, matching `Button`.
- VT-61: A disabled `TreeRow` refuses activation with `Disabled`, and any event kind other than `Press` is unsupported.

## Open questions

- None in version 1.
