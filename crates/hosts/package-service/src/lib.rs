#![doc = include_str!("../README.md")]

mod call;
mod deck;
mod error;
mod worker;

pub use call::{fetch_verified, offer_inventory};
pub use deck::DeckPackages;
pub use error::FetchError;
pub use worker::{Fetch, FetchOutcome, PackageService, PkgPump, WorkerPackages};
