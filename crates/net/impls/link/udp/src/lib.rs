#![doc = include_str!("../README.md")]

mod io;
mod wake;

pub use io::{MAX_DATAGRAMS_PER_TURN, UdpIo};
pub use wake::UdpWake;

#[cfg(test)]
mod tests;
