#![doc = include_str!("../README.md")]

mod advertise;
mod core;
mod handle;
#[cfg(any(test, feature = "harness"))]
pub mod harness;
mod socket;

pub use crate::advertise::ADVERTISE_ENV;
pub use crate::core::link::{
    CallId, Delivery, Entropy, Input, LinkCall, LinkCore, LinkError, LinkOutput, LinkReply,
    MAX_TRUSTED, PeerAddr, Reached, Transmit, Trusted,
};
pub use crate::core::netcore::{Action, Event, FailKind, NetCore, Nonces, Ready, Status, Step};
pub use crate::core::relay::{HomeRelay, Registration, RelayError, RelayStatus};
pub use crate::core::vaddr::VirtualAddrs;
pub use crate::core::{MAX_PEERS, same_endpoint};
pub use crate::handle::{ConfigError, LinkConfig, LinkHandle, LinkParts, LinkPort, PortCall, bind};
pub use crate::socket::{LinkSocket, Sent};
