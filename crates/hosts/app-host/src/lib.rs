#![doc = include_str!("../README.md")]

mod directory;
mod error;
mod host;
mod package;
mod runner;
mod slot;
mod state_batch;
mod status;

pub use directory::{InstancePhase, worker_instance_record};
pub use error::AppHostError;
pub use host::AppHost;
pub use package::AppPackage;
pub use runner::{RunnerDriver, RunnerFactory};
pub use status::InstanceStatus;

#[cfg(test)]
mod tests;
