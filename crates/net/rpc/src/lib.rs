#![doc = include_str!("../README.md")]

mod call;
mod channel;
mod codec;
mod conn;
mod error;
mod router;
#[cfg(feature = "testkit")]
pub mod testkit;
mod wire;

#[cfg(test)]
mod tests;

pub use call::{Incoming, IncomingCall, OutgoingCall, StreamedResponse, StreamedResponseWriter};
pub use channel::{Channel, ChannelReader, ChannelWriter};
pub use codec::{
    FRAME_LEN_BYTES, INTENT_CHANNEL_ID, MAX_FRAME_LEN, SYNC_CHANNEL_ID, StreamHeader,
    TEST_CHANNEL_ID, decode_header, decode_postcard, encode_frame, encode_header, encode_postcard,
};
pub use conn::{PendingStream, RpcConn, RpcPeer};
pub use error::RpcError;
pub use router::{MethodRouter, RpcBoxFuture};
