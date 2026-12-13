#![doc = include_str!("../README.md")]

mod bounds;
mod error;
mod id;
mod manifest;
mod package;
mod rpc;
mod select;

#[cfg(test)]
mod rpc_tests;
#[cfg(test)]
mod tests;

pub use bounds::{
    MAX_PACKAGE_BYTES, PKG_FETCH_DEADLINE, PKG_MAX_CACHE_BYTES, PKG_MAX_CACHED_PACKAGES,
    PKG_MAX_INVENTORY,
};
pub use error::PackageError;
pub use id::{PACKAGE_ID_LEN, PackageId};
pub use manifest::{EXTENSION_POINTS, InstanceMode, Manifest, Runner};
pub use package::Package;
pub use rpc::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, METHOD_GET, METHOD_INVENTORY,
    PkgCodecError, PkgError, decode_canonical, encode_canonical,
};
pub use select::select;
