#![doc = include_str!("../README.md")]

mod advertise;
mod core;
mod handle;
#[cfg(any(test, feature = "harness"))]
pub mod harness;
mod lan;
mod socket;

pub use crate::advertise::ADVERTISE_ENV;
pub use crate::core::link::{
    CallId, Delivery, Direct, Entropy, Input, LinkCall, LinkCore, LinkError, LinkOutput, LinkReply,
    MAX_TRUSTED, PeerAddr, Reached, Transmit, Trusted,
};
pub use crate::core::relay::{HomeRelay, Registration, RelayError, RelayStatus, RelayTestError};
pub use crate::core::{FailKind, MAX_PEERS};
pub use crate::handle::{ConfigError, LinkConfig, LinkHandle, LinkParts, LinkPort, PortCall, bind};
pub use crate::lan::Lan;
pub use crate::socket::{LinkSocket, Sent};
