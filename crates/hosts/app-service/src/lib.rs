#![doc = include_str!("../README.md")]

mod instance;
mod intent;
mod intent_stream;
mod service;

pub use instance::Entropy;
pub use service::{AppService, ServicePump};
