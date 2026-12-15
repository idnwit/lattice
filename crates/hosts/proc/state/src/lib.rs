#![doc = include_str!("../README.md")]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod core;
mod error;
mod journal;
mod process;
mod record;

pub use core::ProcCore;
pub use error::StateError;
pub use journal::{PROC_OUTPUT_CHUNK_MAX_BYTES, PROC_OUTPUT_TAIL_MAX_BYTES, PROC_SLOTS, ReadPlan};
pub use process::ProcessRecord;
pub use record::RetainedRecord;
