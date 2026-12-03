#![doc = include_str!("../README.md")]

mod core;
#[cfg(any(test, feature = "harness"))]
pub mod harness;
mod socket;

pub use crate::core::link::{
    CallId, Delivery, Entropy, Input, LinkCall, LinkCore, LinkError, LinkOutput, LinkReply,
    MAX_TRUSTED, PeerAddr, Reached, Transmit, Trusted,
};
pub use crate::core::netcore::{Action, Event, FailKind, NetCore, Nonces, Ready, Status, Step};
pub use crate::core::vaddr::VirtualAddrs;
pub use crate::core::{MAX_PEERS, same_endpoint};
pub use crate::socket::{LinkSocket, Sent};
