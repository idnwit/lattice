#![doc = include_str!("../README.md")]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
#![deny(clippy::cast_possible_truncation)]

mod config;
mod files;
mod relay;
mod resolve;
mod wire;

pub use config::{ConfigError, ConfigFile, Key};
pub use files::{CONFIG_ENV, SOCKET_FILE, config_path};
pub use relay::{Pin, RelayAddr, RelayId, RelayPlan};
pub use resolve::{DEFAULT_LISTEN, Entry, Layers, RELAY_ENV, Resolved, Source};
pub use wire::{
    CONTROL_VERSION, ControlError, Incoming, MAX_CONTROL_FRAME, Reply, ReplyReader, Request,
    RequestReader, encode_reply, encode_request, file_hash,
};
