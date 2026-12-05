#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod contact;
mod frame;
mod host;
mod message;
mod pair;
mod stream;

pub use contact::{Contact, ContactError, Scheme};
pub use frame::{Decoded, FrameDecoder, FrameError, MAX_FRAME_LEN, encode};
pub use host::{Host, HostError, HostPort};
pub use message::{ActionId, Change, Message, SubscribeMode};
pub use pair::{
    CONNECT_INFO_MAX, ConnectInfo, ConnectInfoError, NAME_MAX_CHARS, PAIR_FRAME_MAX, PAIR_ID_LEN,
    PAIR_KEY_LEN, PAIR_TIMEOUT, PAIR_TTL, PairId, PairKey, PairMac, one_line_name,
};
pub use stream::{Have, MAX_STREAM_ID_LEN, Seq, StreamId, StreamIdError, StreamInfo, StreamKind};

/// Sync protocol version sent in `Hello`.
pub const PROTOCOL_VERSION: u16 = 1;
