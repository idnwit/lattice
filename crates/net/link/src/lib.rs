#![doc = include_str!("../README.md")]

mod datagram;
mod peer_link;
mod types;

pub use datagram::{DatagramEvent, DatagramIo, FailKind, LinkIoError, SendOutcome, Transmit};
pub use peer_link::{LinkError, LinkInput, LinkOutput, PeerLink};
pub use types::{CallId, Contact, LinkStatus, NodeId};
