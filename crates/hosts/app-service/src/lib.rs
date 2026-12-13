#![doc = include_str!("../README.md")]

mod intent;
mod service;

pub use service::{AppService, ServicePump};
