#![doc = include_str!("../README.md")]

mod error;
mod owner;
mod owner_channel;
mod replica;

pub use error::SyncChannelError;
pub use owner::{OWNER_COMMAND_QUEUE_LEN, OWNER_EVENT_QUEUE_LEN, OwnerPump, OwnerService};
pub use owner_channel::OwnerChannel;
pub use replica::{ServeEnd, serve_replica};

#[cfg(test)]
mod tests;
