#![doc = include_str!("../README.md")]

mod io;
mod network;

pub use io::LoopbackIo;
pub use network::LoopbackNetwork;
