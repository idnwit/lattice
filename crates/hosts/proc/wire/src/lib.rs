#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod frame;
mod tlv;

pub use frame::{Frame, FrameDecoder, FrameError, MAX_FRAME_LEN};
pub use tlv::{Fields, Payload};
