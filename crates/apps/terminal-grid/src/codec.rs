use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::bounds::{
    MAX_GRID_COLS_USIZE, MAX_GRID_PATCH_BYTES, MAX_GRID_PATCH_OPS, MAX_GRID_ROWS_USIZE,
    MAX_GRID_RUN_TEXT_BYTES, MAX_GRID_SNAPSHOT_BYTES,
};
use crate::error::GridError;
use crate::ops::{EraseOp, GridOp, GridPatch, ScrollOp, WriteOp};
use crate::screen::{Color, Cursor, Row, Run, Size, Snapshot};

#[derive(Deserialize)]
struct RawSize {
    cols: u32,
    rows: u32,
}

struct RawText(String);

struct TextVisitor;

impl Visitor<'_> for TextVisitor {
    type Value = RawText;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "run text of at most {MAX_GRID_RUN_TEXT_BYTES} bytes"
        )
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        if value.len() > MAX_GRID_RUN_TEXT_BYTES {
            return Err(E::custom("run text exceeds grid bound"));
        }
        Ok(RawText(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        if value.len() > MAX_GRID_RUN_TEXT_BYTES {
            return Err(E::custom("run text exceeds grid bound"));
        }
        Ok(RawText(value))
    }
}

impl<'de> Deserialize<'de> for RawText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(TextVisitor)
    }
}

struct BoundedVec<T, const LIMIT: usize>(Vec<T>);

struct BoundedSeqVisitor<T, const LIMIT: usize> {
    marker: PhantomData<T>,
}

impl<'de, T, const LIMIT: usize> Visitor<'de> for BoundedSeqVisitor<T, LIMIT>
where
    T: Deserialize<'de>,
{
    type Value = BoundedVec<T, LIMIT>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a sequence of at most {LIMIT} items")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let hint = seq.size_hint();
        if hint.is_some_and(|len| len > LIMIT) {
            return Err(de::Error::custom("sequence length exceeds grid bound"));
        }
        let mut out = Vec::with_capacity(hint.unwrap_or(0).min(LIMIT));
        while let Some(item) = seq.next_element()? {
            if out.len() >= LIMIT {
                return Err(de::Error::custom("sequence length exceeds grid bound"));
            }
            out.push(item);
        }
        Ok(BoundedVec(out))
    }
}

impl<'de, T, const LIMIT: usize> Deserialize<'de> for BoundedVec<T, LIMIT>
where
    T: Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(BoundedSeqVisitor {
            marker: PhantomData,
        })
    }
}

#[derive(Deserialize)]
struct RawRun {
    text: RawText,
    fg: Color,
    bg: Color,
    attrs: u8,
}

#[derive(Deserialize)]
struct RawRow {
    runs: BoundedVec<RawRun, MAX_GRID_COLS_USIZE>,
}

#[derive(Deserialize)]
struct RawSnapshot {
    size: RawSize,
    rows: BoundedVec<RawRow, MAX_GRID_ROWS_USIZE>,
    cursor: Cursor,
}

#[derive(Deserialize)]
struct RawWrite {
    row: u32,
    col: u32,
    len: u32,
    runs: BoundedVec<RawRun, MAX_GRID_COLS_USIZE>,
}

#[derive(Deserialize)]
struct RawErase {
    row: u32,
    col: u32,
    len: u32,
}

#[derive(Deserialize)]
struct RawScroll {
    top: u32,
    bottom: u32,
    n: u32,
}

#[derive(Deserialize)]
enum RawGridOp {
    Write(RawWrite),
    Erase(RawErase),
    ScrollUp(RawScroll),
    ScrollDown(RawScroll),
    Clear,
    SetCursor(Cursor),
    Replace(RawSnapshot),
}

#[derive(Deserialize)]
struct RawGridPatch {
    ops: BoundedVec<RawGridOp, MAX_GRID_PATCH_OPS>,
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub(crate) fn encode_canonical<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}

/// Encodes one canonical snapshot payload.
pub fn encode_snapshot(snapshot: &Snapshot) -> Vec<u8> {
    encode_canonical(snapshot)
}

/// Decodes and validates one canonical snapshot payload.
///
/// Strictness is decode-then-reencode equality: malformed, trailing, and
/// non-minimal varint bytes fail as [`GridError::Decode`]. Validation
/// rejects noncanonical or out-of-range screens and reserved attrs.
///
/// # Errors
///
/// [`GridError::Bound`] over `MAX_GRID_SNAPSHOT_BYTES`, or any decode or
/// snapshot validation error.
pub fn decode_snapshot(bytes: &[u8]) -> Result<Snapshot, GridError> {
    if bytes.len() > MAX_GRID_SNAPSHOT_BYTES {
        return Err(GridError::Bound {
            what: "snapshot_bytes",
        });
    }
    let raw: RawSnapshot = postcard::from_bytes(bytes).map_err(|_| GridError::Decode)?;
    let snapshot = snapshot_from_raw(raw)?;
    if encode_snapshot(&snapshot) != bytes {
        return Err(GridError::Decode);
    }
    Ok(snapshot)
}

/// Encodes one canonical patch payload.
pub fn encode_patch(patch: &GridPatch) -> Vec<u8> {
    encode_canonical(patch)
}

/// Decodes and structurally validates one canonical patch payload.
///
/// State-relative checks (`row < rows`, `col + len <= cols`, cursor bounds,
/// and scroll `bottom < rows`) run in [`crate::apply_patch`].
///
/// # Errors
///
/// [`GridError::Bound`] over `MAX_GRID_PATCH_BYTES`, or any decode or
/// patch validation error.
pub fn decode_patch(bytes: &[u8]) -> Result<GridPatch, GridError> {
    if bytes.len() > MAX_GRID_PATCH_BYTES {
        return Err(GridError::Bound {
            what: "patch_bytes",
        });
    }
    let raw: RawGridPatch = postcard::from_bytes(bytes).map_err(|_| GridError::Decode)?;
    let patch = patch_from_raw(raw)?;
    if encode_patch(&patch) != bytes {
        return Err(GridError::Decode);
    }
    Ok(patch)
}

pub(crate) fn encoded_op_len(op: &GridOp) -> usize {
    encode_canonical(op).len()
}

fn convert_runs(raw: Vec<RawRun>) -> Result<Vec<Run>, GridError> {
    raw.into_iter()
        .map(|run| Run::try_new(run.text.0, run.fg, run.bg, run.attrs))
        .collect()
}

fn snapshot_from_raw(raw: RawSnapshot) -> Result<Snapshot, GridError> {
    let size = Size::try_new(raw.size.cols, raw.size.rows)?;
    let rows = raw
        .rows
        .0
        .into_iter()
        .map(|row| Row::try_new(convert_runs(row.runs.0)?))
        .collect::<Result<Vec<_>, _>>()?;
    Snapshot::try_new(size, rows, raw.cursor)
}

fn scroll_from_raw(raw: RawScroll) -> Result<ScrollOp, GridError> {
    ScrollOp::try_new(raw.top, raw.bottom, raw.n)
}

fn op_from_raw(raw: RawGridOp) -> Result<GridOp, GridError> {
    match raw {
        RawGridOp::Write(write) => Ok(GridOp::Write(WriteOp::try_new(
            write.row,
            write.col,
            write.len,
            convert_runs(write.runs.0)?,
        )?)),
        RawGridOp::Erase(erase) => Ok(GridOp::Erase(EraseOp::try_new(
            erase.row, erase.col, erase.len,
        )?)),
        RawGridOp::ScrollUp(scroll) => Ok(GridOp::ScrollUp(scroll_from_raw(scroll)?)),
        RawGridOp::ScrollDown(scroll) => Ok(GridOp::ScrollDown(scroll_from_raw(scroll)?)),
        RawGridOp::Clear => Ok(GridOp::Clear),
        RawGridOp::SetCursor(cursor) => Ok(GridOp::SetCursor(cursor)),
        RawGridOp::Replace(snapshot) => Ok(GridOp::Replace(snapshot_from_raw(snapshot)?)),
    }
}

fn patch_from_raw(raw: RawGridPatch) -> Result<GridPatch, GridError> {
    let ops = raw
        .ops
        .0
        .into_iter()
        .map(op_from_raw)
        .collect::<Result<Vec<_>, _>>()?;
    GridPatch::try_new(ops)
}
