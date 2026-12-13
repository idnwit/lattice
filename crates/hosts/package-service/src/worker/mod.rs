//! The worker side of the `pkg` methods.

mod core;
mod service;

#[cfg(test)]
mod core_tests;

pub use self::core::{Fetch, FetchOutcome, WorkerPackages};
pub use self::service::{PackageService, PkgPump};
