#![doc = include_str!("../README.md")]

mod client;
mod commands;
mod error;
mod events;
mod io;
mod path;

pub use client::ProcClient;
pub use commands::{Opened, Spawned};
pub use error::ClientError;
pub use path::{default_socket_path, runtime_dir, socket_in_runtime_dir};
