#![doc = include_str!("../README.md")]

mod bounds;
mod error;
mod id;
mod manifest;
mod package;
mod select;

#[cfg(test)]
mod tests;

pub use bounds::{
    MAX_PACKAGE_BYTES, PKG_MAX_CACHE_BYTES, PKG_MAX_CACHED_PACKAGES, PKG_MAX_INVENTORY,
};
pub use error::PackageError;
pub use id::{PACKAGE_ID_LEN, PackageId};
pub use manifest::{EXTENSION_POINTS, InstanceMode, Manifest, Runner};
pub use package::Package;
pub use select::select;
