#![doc = include_str!("../README.md")]

mod addr;
mod datagram;
mod peer_link;
mod types;

pub use addr::{Chain, ChainParseError, PeerAddr, PeerAddrParseError, dedupe_chains};
pub use datagram::{DatagramEvent, DatagramIo, FailKind, LinkIoError, SendOutcome, Transmit};
pub use peer_link::{LinkError, LinkInput, LinkOutput, MAX_DATAGRAM, PeerLink};
pub use types::{NodeId, NodeIdHexError, PathKind, PeerState};
