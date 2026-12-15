#![doc = include_str!("../README.md")]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod bounds;
mod decode;
mod encode;
mod error;
mod ids;
mod reply;
mod request;
mod tags;
mod types;

pub use bounds::{
    JOURNAL_ID_BYTES, MAX_PTY_COLS, MAX_PTY_ROWS, MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS,
    MAX_SPAWN_NAME_BYTES, PROC_JOURNAL_BUDGET_MAX, PROC_MAX_META_BYTES, PROC_MIN_JOURNAL_BUDGET,
    PROC_SLOTS, PROTOCOL_VERSION, SIGNAL_MAX, SIGNAL_MIN,
};
pub use decode::{decode_reply, decode_request};
pub use encode::{encode_reply, encode_request};
pub use error::{ErrorCode, ProcessError};
pub use ids::{Epoch, JournalId, Offset, ProcId, ProcRef, Seq};
pub use reply::{JournalInfo, ProcessInfo, Reply};
pub use request::{Request, SpawnSpec};
pub use types::{
    CloseMode, EntryKind, ExitStatus, Signal, Size, TemplateName, valid_signo, validate_hello,
};
