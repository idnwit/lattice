#![doc = include_str!("../README.md")]

mod config;
mod data_dir;
mod error;
mod identity;
mod payload;
mod store;

#[cfg(test)]
mod tests;

pub use config::{Config, MAX_CONFIG_CHAINS, PeerPin, Role, StartupPin};
pub use data_dir::{data_dir, data_dir_from_env};
pub use error::{PairingError, Result};
pub use identity::{IDENTITY_KEY_FILE, load_or_create_identity};
pub use payload::{
    MAX_PAIR_PAYLOAD_BYTES, parse_payload, render_config_payload, render_invite_payload,
};
pub use store::{CONFIG_FILE, load_config, save_config, upsert_and_save_config, write_atomic};

#[cfg(test)]
mod tests_invite;
#[cfg(test)]
mod tests_relay;
#[cfg(test)]
mod tests_worker;
