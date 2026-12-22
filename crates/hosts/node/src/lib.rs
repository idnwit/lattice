#![doc = include_str!("../README.md")]

mod block_on;
mod config;
mod conn;
mod error;
mod incoming;
mod live_pin;
mod runtime;
mod status;
#[cfg(feature = "testkit")]
mod testkit;

pub use config::NodeOptions;
pub use conn::{NodeChannel, NodeConn, NodeStreamedResponse};
pub use error::{LivePinError, NodeError, NodeOpError};
pub use incoming::{Incoming, MAX_CONSECUTIVE_BAD_STREAMS, NodeConnIncoming, NodeIncoming};
pub use live_pin::LIVE_PIN_COMMAND_CAPACITY;
pub use runtime::{NodeDialer, NodeHandle, NodeRuntime};
pub use status::{PeerStatus, StatusMap};
