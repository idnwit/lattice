#![doc = include_str!("../README.md")]

mod error;
mod owner;
mod owner_channel;
mod owner_router;
mod replica;
mod replica_link;

pub use error::SyncChannelError;
pub use owner::OwnerService;
pub use owner_channel::OwnerChannel;
pub use owner_router::{OWNER_COMMAND_QUEUE_LEN, OWNER_EVENT_QUEUE_LEN, OwnerPump, OwnerRouter};
pub use replica::{ReplicaChannel, ServeEnd, open_replica_channel, serve_replica};
pub use replica_link::{
    REPLICA_COMMAND_QUEUE_LEN, REPLICA_FRAME_QUEUE_LEN, ReplicaLink, ReplicaPump,
};

#[cfg(test)]
mod tests;
