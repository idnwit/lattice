#![doc = include_str!("../README.md")]

mod core;

pub use crate::core::netcore::{Action, Event, FailKind, NetCore, Nonces, Ready, Status, Step};
pub use crate::core::vaddr::VirtualAddrs;
pub use crate::core::{MAX_PEERS, same_endpoint};
