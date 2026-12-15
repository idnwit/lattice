use std::time::Duration;

/// Largest supported grid width in cells (`MAX_GRID_COLS`).
pub const MAX_GRID_COLS: u32 = 256;
/// Largest supported grid height in rows (`MAX_GRID_ROWS`).
pub const MAX_GRID_ROWS: u32 = 96;
/// Largest canonical snapshot payload in bytes (`MAX_GRID_SNAPSHOT_BYTES`).
pub const MAX_GRID_SNAPSHOT_BYTES: usize = 1_032_512;
/// Largest canonical patch payload in bytes (`MAX_GRID_PATCH_BYTES`).
pub const MAX_GRID_PATCH_BYTES: usize = 1_032_512;
/// Most ops allowed in one patch (`MAX_GRID_PATCH_OPS`).
pub const MAX_GRID_PATCH_OPS: usize = 1_024;
/// Longest publication hold for one synchronized update (`MAX_SYNC_UPDATE_HOLD`).
pub const MAX_SYNC_UPDATE_HOLD: Duration = Duration::from_millis(100);
/// Largest UTF-8 bytes of one cell cluster (`MAX_CELL_BYTES` of view-tree v1).
pub const MAX_CELL_BYTES: usize = 32;

/// Attribute bit: bold (bit 0).
pub const ATTR_BOLD: u8 = 0x01;
/// Attribute bit: dim (bit 1).
pub const ATTR_DIM: u8 = 0x02;
/// Attribute bit: italic (bit 2).
pub const ATTR_ITALIC: u8 = 0x04;
/// Attribute bit: underline (bit 3).
pub const ATTR_UNDERLINE: u8 = 0x08;
/// Attribute bit: inverse (bit 4).
pub const ATTR_INVERSE: u8 = 0x10;
/// Reserved attribute bits 5–7; must be zero in v1.
pub const ATTR_RESERVED_MASK: u8 = 0xE0;

pub(crate) const MAX_GRID_COLS_USIZE: usize = MAX_GRID_COLS as usize;
pub(crate) const MAX_GRID_ROWS_USIZE: usize = MAX_GRID_ROWS as usize;
pub(crate) const MAX_GRID_RUN_TEXT_BYTES: usize = 8192;

const _: () = {
    assert!(MAX_GRID_COLS == 256);
    assert!(MAX_GRID_ROWS == 96);
    assert!(MAX_GRID_SNAPSHOT_BYTES == 1_032_512);
    assert!(MAX_GRID_PATCH_BYTES == 1_032_512);
    assert!(MAX_GRID_PATCH_OPS == 1_024);
    assert!(MAX_SYNC_UPDATE_HOLD.as_millis() == 100);
    assert!(MAX_CELL_BYTES == 32);
    assert!(MAX_GRID_COLS_USIZE == 256);
    assert!(MAX_GRID_ROWS_USIZE == 96);
    assert!(MAX_GRID_RUN_TEXT_BYTES == MAX_GRID_COLS_USIZE * MAX_CELL_BYTES);
    assert!(MAX_GRID_COLS == lattice_view_tree::MAX_TERMINAL_COLS);
    assert!(MAX_GRID_ROWS == lattice_view_tree::MAX_TERMINAL_ROWS);
    assert!(MAX_CELL_BYTES == lattice_view_tree::MAX_CELL_BYTES);
    assert!(ATTR_RESERVED_MASK == 0xE0);
};
