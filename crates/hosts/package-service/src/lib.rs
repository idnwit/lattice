#![doc = include_str!("../README.md")]

mod call;
mod error;
mod worker;

pub use error::FetchError;
pub use worker::{Fetch, FetchOutcome, PackageService, PkgPump, WorkerPackages};
