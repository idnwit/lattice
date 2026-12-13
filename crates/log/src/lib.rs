#![doc = include_str!("../README.md")]

mod bound;
mod error;
mod init;
mod limits;
mod naming;
mod owner_only;
mod rotate;
mod sink;
mod worker;

pub use error::InitError;
pub use init::{LogGuard, Stderr, init, init_stdout};
pub use limits::LOG_DIR_NAME;

#[cfg(test)]
mod tests;
