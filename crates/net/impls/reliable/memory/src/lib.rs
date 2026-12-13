#![doc = include_str!("../README.md")]

mod broker;
mod conn;
mod signal;
mod stream;

pub use conn::{ACCEPT_BACKLOG, MemoryConn, conn_pair};
pub use stream::{MemoryRecvStream, MemorySendStream, STREAM_QUEUE_LEN};

#[cfg(test)]
mod tests;
