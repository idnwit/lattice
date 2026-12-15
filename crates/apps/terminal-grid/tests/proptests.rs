//! Fixed-seed proptests of the GridScreen invariants and delta oracle
//! (`docs/specs/apps/01-terminal-gridscreen.md`).

#![expect(
    clippy::expect_used,
    reason = "generated snapshots and patches are valid by construction"
)]

use lattice_terminal_grid::{
    Color, Cursor, CursorShape, EraseOp, GridError, GridOp, GridPatch, MAX_GRID_PATCH_BYTES,
    MAX_GRID_PATCH_OPS, Row, Run, ScrollOp, Size, Snapshot, WriteOp, apply_patch,
    apply_patch_bytes, decode_patch, decode_snapshot, diff_snapshots, encode_patch,
    encode_snapshot,
};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

// Repository convention (.rules/verification.md CI): a deterministic fixed
// seed helper named `fixed_cases` used by every proptest in this file.
fn fixed_cases(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_0039),
        ..ProptestConfig::default()
    }
}

#[derive(Clone, Debug)]
struct CellSpec {
    text: &'static str,
    width: u32,
    fg: Color,
    bg: Color,
    attrs: u8,
}

fn color() -> impl Strategy<Value = Color> {
    prop_oneof![
        Just(Color::Default),
        any::<u8>().prop_map(Color::Palette),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(r, g, b)| Color::Rgb { r, g, b }),
    ]
}

fn cell_spec() -> impl Strategy<Value = CellSpec> {
    let token = prop_oneof![
        Just(("a", 1_u32)),
        Just(("b", 1)),
        Just((" ", 1)),
        Just(("e\u{0301}", 1)),
        Just(("界", 2)),
        Just(("😀", 2)),
        Just(("é", 1)),
    ];
    (token, color(), color(), 0_u8..=0x1F).prop_map(|((text, width), fg, bg, attrs)| CellSpec {
        text,
        width,
        fg,
        bg,
        attrs,
    })
}

fn row_spec(cols: u32) -> impl Strategy<Value = Vec<CellSpec>> {
    proptest::collection::vec(cell_spec(), 0..=(cols as usize))
}

type CursorRaw = (u32, u32, bool, u8, bool);

fn build_snapshot(
    cols: u32,
    row_specs: Vec<Vec<CellSpec>>,
    cursor_raw: CursorRaw,
) -> Option<Snapshot> {
    let row_count = u32::try_from(row_specs.len()).ok()?;
    let mut rows = Vec::with_capacity(row_specs.len());
    for mut specs in row_specs {
        while specs.last().is_some_and(CellSpec::is_blank_default) {
            specs.pop();
        }
        let mut width = 0_u32;
        for spec in &specs {
            width += spec.width;
            if width > cols {
                return None;
            }
        }
        let mut parts: Vec<(String, Color, Color, u8)> = Vec::new();
        for spec in specs {
            match parts.last_mut() {
                Some((buffer, fg, bg, attrs))
                    if *fg == spec.fg && *bg == spec.bg && *attrs == spec.attrs =>
                {
                    buffer.push_str(spec.text);
                }
                _ => parts.push((spec.text.to_owned(), spec.fg, spec.bg, spec.attrs)),
            }
        }
        let runs = parts
            .into_iter()
            .map(|(text, fg, bg, attrs)| Run::try_new(text, fg, bg, attrs).ok())
            .collect::<Option<Vec<_>>>()?;
        let row = if runs.is_empty() {
            Row::blank()
        } else {
            Row::try_new(runs).ok()?
        };
        rows.push(row);
    }
    let size = Size::try_new(cols, row_count).ok()?;
    let (row, col, visible, shape, blink) = cursor_raw;
    let shape = match shape {
        0 => CursorShape::Default,
        1 => CursorShape::Block,
        2 => CursorShape::Underline,
        _ => CursorShape::Bar,
    };
    let cursor = Cursor::new(row % row_count, col % cols, visible, shape, blink);
    Snapshot::try_new(size, rows, cursor).ok()
}

impl CellSpec {
    fn is_blank_default(&self) -> bool {
        self.text == " "
            && self.width == 1
            && self.fg == Color::Default
            && self.bg == Color::Default
            && self.attrs == 0
    }
}

fn arb_snapshot() -> impl Strategy<Value = Snapshot> {
    (1_u32..=6, 1_u32..=4).prop_flat_map(|(cols, rows)| {
        (
            Just((cols, rows)),
            proptest::collection::vec(row_spec(cols), rows as usize..=rows as usize),
            (
                0_u32..rows,
                0_u32..cols,
                any::<bool>(),
                0_u8..4,
                any::<bool>(),
            ),
        )
            .prop_filter_map("valid generated snapshot", move |(_, specs, cursor)| {
                build_snapshot(cols, specs, cursor)
            })
    })
}

fn arb_same_size_pair() -> impl Strategy<Value = (Snapshot, Snapshot)> {
    (1_u32..=6, 1_u32..=4).prop_flat_map(|(cols, rows)| {
        (
            proptest::collection::vec(row_spec(cols), rows as usize..=rows as usize),
            proptest::collection::vec(row_spec(cols), rows as usize..=rows as usize),
            (
                0_u32..rows,
                0_u32..cols,
                any::<bool>(),
                0_u8..4,
                any::<bool>(),
            ),
            (
                0_u32..rows,
                0_u32..cols,
                any::<bool>(),
                0_u8..4,
                any::<bool>(),
            ),
        )
            .prop_filter_map(
                "valid generated pair",
                move |(old_specs, new_specs, old_cursor, new_cursor)| {
                    let old = build_snapshot(cols, old_specs, old_cursor)?;
                    let new = build_snapshot(cols, new_specs, new_cursor)?;
                    Some((old, new))
                },
            )
    })
}

proptest! {
    #![proptest_config(fixed_cases(96))]

    #[test]
    fn canonical_snapshot_roundtrip(snap in arb_snapshot()) {
        let bytes = encode_snapshot(&snap);
        let decoded = decode_snapshot(&bytes).expect("canonical bytes decode");
        prop_assert_eq!(&decoded, &snap);
        prop_assert_eq!(encode_snapshot(&decoded), bytes);
        prop_assert_eq!(decoded.rows().len() as u32, decoded.size().rows(), "INV-GS-1");
    }

    #[test]
    fn diff_oracle_apply_and_bounds((old, new) in arb_same_size_pair()) {
        if old == new {
            prop_assert!(diff_snapshots(&old, &new).is_none());
        } else {
            let emitted = diff_snapshots(&old, &new).expect("different screens produce a patch");
            let applied = apply_patch(&old, &emitted).expect("emitted patch applies");
            prop_assert_eq!(&applied, &new, "diff oracle exact equality");
            prop_assert_eq!(applied.rows().len() as u32, applied.size().rows(), "INV-GS-1");
            let replace = make_patch(vec![GridOp::Replace(new.clone())]);
            let patch_bytes = encode_patch(&emitted);
            let replace_bytes = encode_patch(&replace);
            prop_assert!(patch_bytes.len() <= replace_bytes.len(), "patch never larger than replace");
            if !matches!(emitted.ops(), [GridOp::Replace(_)]) {
                prop_assert!(patch_bytes.len() < replace_bytes.len(), "strictly smaller than replace");
            }
            prop_assert!(emitted.ops().len() <= MAX_GRID_PATCH_OPS);
            prop_assert!(patch_bytes.len() <= MAX_GRID_PATCH_BYTES);
            prop_assert_eq!(decode_patch(&patch_bytes).expect("canonical patch decodes"), emitted.clone());
            prop_assert_eq!(diff_snapshots(&old, &new), Some(emitted.clone()), "INV-GS-3 determinism");
            let bytes_result = apply_patch_bytes(&encode_snapshot(&old), &patch_bytes)
                .expect("canonical bytes apply");
            prop_assert_eq!(bytes_result, encode_snapshot(&new));
        }
    }

    #[test]
    fn diff_any_pair_oracle(old in arb_snapshot(), new in arb_snapshot()) {
        if old == new {
            prop_assert!(diff_snapshots(&old, &new).is_none());
        } else {
            let emitted = diff_snapshots(&old, &new).expect("changed screens produce a patch");
            if old.size() != new.size() {
                prop_assert_eq!(
                    emitted.clone(),
                    make_patch(vec![GridOp::Replace(new.clone())]),
                    "geometry uses replace"
                );
            }
            let applied = apply_patch(&old, &emitted).expect("emitted patch applies");
            prop_assert_eq!(&applied, &new);
        }
    }

    #[test]
    fn invalid_patch_is_atomic_and_old_state_is_untouched(snap in arb_snapshot()) {
        let old_bytes = encode_snapshot(&snap);
        let invalid = EraseOp::try_new(snap.size().rows(), 0, 1).expect("structural erase");
        let multi = GridPatch::try_new(vec![
            GridOp::Clear,
            GridOp::Erase(invalid),
        ])
        .expect("structural patch");
        prop_assert_eq!(
            apply_patch(&snap, &multi),
            Err(GridError::OpOutOfRange),
            "invalid op voids the whole patch"
        );
        prop_assert_eq!(encode_snapshot(&snap), old_bytes, "old snapshot unchanged");
    }

    #[test]
    fn multi_write_apply_never_loses_cells(
        snap in arb_snapshot(),
        plans in proptest::collection::vec(write_plan(), 1..=6),
    ) {
        let ops: Vec<GridOp> = plans
            .iter()
            .filter_map(|plan| build_plan_op(&snap, plan))
            .collect();
        if !ops.is_empty() {
            let emitted = make_patch(ops);
            match apply_patch(&snap, &emitted) {
                Ok(new) => {
                    prop_assert_eq!(new.rows().len() as u32, new.size().rows(), "INV-GS-1");
                    let bytes = encode_snapshot(&new);
                    prop_assert_eq!(decode_snapshot(&bytes).expect("canonical"), new.clone());
                    if new != snap {
                        let diff = diff_snapshots(&snap, &new).expect("changed screen");
                        prop_assert_eq!(apply_patch(&snap, &diff).expect("diff applies"), new);
                    }
                }
                Err(err) => prop_assert_eq!(err, GridError::Unencodable, "only unencodable fails"),
            }
        }
    }

    #[test]
    fn scroll_apply_preserves_wide_cells(
        snap in arb_snapshot(),
        top_raw in any::<u32>(),
        bottom_raw in any::<u32>(),
        n_raw in 1_u32..=12,
        up in any::<bool>(),
    ) {
        let rows = snap.size().rows();
        let left = top_raw % rows;
        let right = bottom_raw % rows;
        let (top, bottom) = if left <= right { (left, right) } else { (right, left) };
        let scroll = ScrollOp::try_new(top, bottom, n_raw).expect("valid scroll bounds");
        let op = if up { GridOp::ScrollUp(scroll) } else { GridOp::ScrollDown(scroll) };
        let emitted = make_patch(vec![op]);
        let out = apply_patch(&snap, &emitted).expect("scroll always applies");
        prop_assert_eq!(out.rows().len() as u32, out.size().rows(), "INV-GS-1");
        prop_assert_eq!(
            decode_snapshot(&encode_snapshot(&out)).expect("canonical"),
            out.clone()
        );
        for row in 0..rows {
            if row < top || row > bottom {
                prop_assert_eq!(
                    snap.rows()[row as usize].clone(),
                    out.rows()[row as usize].clone(),
                    "outside region unchanged"
                );
            }
        }
        if out != snap {
            let diff = diff_snapshots(&snap, &out).expect("changed screen");
            prop_assert_eq!(apply_patch(&snap, &diff).expect("diff applies"), out);
        }
    }

    #[test]
    fn arbitrary_bytes_decode_never_panics(
        bytes in proptest::collection::vec(any::<u8>(), 0..128),
    ) {
        drop(decode_snapshot(&bytes));
        drop(decode_patch(&bytes));
    }
}

const WRITE_TOKENS: [&str; 9] = ["a", "b", "界", "好", "😀", "👨\u{200d}", "👩", "🇺", "🇸"];

#[derive(Clone, Debug)]
struct WritePlan {
    row: u32,
    col: u32,
    token: u8,
    fg: u8,
    attrs: u8,
}

fn write_plan() -> impl Strategy<Value = WritePlan> {
    (0_u32..4, 0_u32..6, 0_u8..9, 0_u8..4, 0_u8..4).prop_map(|(row, col, token, fg, attrs)| {
        WritePlan {
            row,
            col,
            token,
            fg,
            attrs,
        }
    })
}

fn text_width(text: &str) -> Option<u32> {
    let run = Run::try_new(text, Color::Default, Color::Default, 0).ok()?;
    (1..=4).find(|len| WriteOp::try_new(0, 0, *len, vec![run.clone()]).is_ok())
}

fn build_plan_op(snap: &Snapshot, plan: &WritePlan) -> Option<GridOp> {
    let token = WRITE_TOKENS[usize::from(plan.token)];
    let width = text_width(token)?;
    if plan.row >= snap.size().rows() || plan.col >= snap.size().cols() {
        return None;
    }
    if plan.col.checked_add(width)? > snap.size().cols() {
        return None;
    }
    let fg = match plan.fg {
        0 => Color::Default,
        1 => Color::Palette(1),
        2 => Color::Palette(2),
        _ => Color::Rgb { r: 1, g: 2, b: 3 },
    };
    let run = Run::try_new(token, fg, Color::Default, plan.attrs).ok()?;
    let write = WriteOp::try_new(plan.row, plan.col, width, vec![run]).ok()?;
    Some(GridOp::Write(write))
}

fn make_patch(ops: Vec<GridOp>) -> GridPatch {
    GridPatch::try_new(ops).expect("valid test patch")
}
