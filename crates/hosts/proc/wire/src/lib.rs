#![doc = include_str!("../README.md")]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod frame;
mod tlv;

pub use frame::{Frame, FrameDecoder, FrameError, MAX_FRAME_LEN, encode_frame};
pub use tlv::{Fields, Payload};
