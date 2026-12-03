#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod candidates;
mod client;
mod codec;
mod engine;
mod link;
mod peer;
mod probe;
mod record;
mod table;

pub use candidates::{Candidates, MAX_CANDIDATES, SignedCandidates};
pub use client::{
    ClientEvent, ID_MISMATCH_LIMIT, IdError, KEEPALIVE_INTERVAL, REGISTER_FAST, REGISTER_RETRY,
    RelayClient, SILENCE_LIMIT,
};
pub use codec::{
    CodecError, Datagram, MsgKind, ObservedAddr, RelayMsg, SEND_HEADER_LEN, Token, classify,
    decode, encode,
};
pub use engine::{DEFAULT_TTL, EngineOutput, Now, RelayEngine, Transmit};
pub use link::{
    AEAD_TAG_LEN, COOKIE_REPLY_LEN, DATA_MIN_LEN, INIT_LEN, LinkCookieReply, LinkData, LinkInit,
    LinkMsg, LinkResp, RESP_LEN, SessionIndex, UNKNOWN_INDEX_LEN,
};
pub use peer::PeerMsg;
pub use probe::{ProbeAnswer, encode_probe, probe_answer};
pub use record::LinkRecord;
