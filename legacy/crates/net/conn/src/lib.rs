#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod connect;
mod identity;
mod pair;

pub use connect::{ConnectError, connect};
pub use identity::{Identity, Proof, Record, Sender, Signed};
pub use pair::{PairError, pair_mac, request_pair, verify_pair};

#[cfg(test)]
mod tests;
