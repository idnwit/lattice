//! Pure mapping from `lattice-deck-model` frames to renderable descriptions.
//!
//! Every presentation decision of the specs lives here, so it is testable
//! without a window; `render` only turns descriptions into GPUI elements.

pub(crate) mod add_worker;
pub(crate) mod app_picker;
pub(crate) mod cell_geometry;
pub(crate) mod cell_shape;
pub(crate) mod destructive_confirm;
pub(crate) mod glyph;
pub(crate) mod notice;
pub(crate) mod overlay;
pub(crate) mod pane;
pub(crate) mod project_create;
pub(crate) mod projects;
pub(crate) mod rename;
pub(crate) mod selection;
pub(crate) mod terminal;
pub(crate) mod text_batch;
pub(crate) mod tree;
pub(crate) mod worker_stats;
