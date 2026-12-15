#![doc = include_str!("../README.md")]

mod apply;
mod bounds;
mod cell;
mod codec;
mod diff;
mod domain;
mod error;
mod grid;
mod ops;
mod screen;

pub use apply::{apply_patch, apply_patch_bytes};
pub use bounds::{
    ATTR_BOLD, ATTR_DIM, ATTR_INVERSE, ATTR_ITALIC, ATTR_RESERVED_MASK, ATTR_UNDERLINE,
    MAX_CELL_BYTES, MAX_GRID_COLS, MAX_GRID_PATCH_BYTES, MAX_GRID_PATCH_OPS, MAX_GRID_ROWS,
    MAX_GRID_SNAPSHOT_BYTES, MAX_SYNC_UPDATE_HOLD,
};
pub use codec::{decode_patch, decode_snapshot, encode_patch, encode_snapshot};
pub use diff::diff_snapshots;
pub use domain::{
    GRID_SCREEN_TYPE_NAME, GRID_SCREEN_VERSION, GridScreenDomain, grid_screen_domain,
    grid_screen_registry,
};
pub use error::GridError;
pub use ops::{EraseOp, GridOp, GridPatch, ScrollOp, WriteOp};
pub use screen::{Color, Cursor, CursorShape, Row, Run, Size, Snapshot};
