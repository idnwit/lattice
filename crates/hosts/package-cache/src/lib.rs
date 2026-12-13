#![doc = include_str!("../README.md")]

mod cache;
mod error;
mod fs;
mod index;
mod store;

#[cfg(test)]
mod tests;

pub use cache::{CachedPackage, DiscardReason, Discarded, Installed, PackageCache};
pub use error::{CacheBound, CacheError};
pub use fs::FsStore;
pub use store::{MemoryStore, PackageStore, StoreEntry};
