//! Canonical postcard payloads of the `pkg` RPC methods exactly per
//! `docs/specs/app_sdk/12-package-rpc.md`.
//!
//! Request records encode fields in table order (PKR-2). Every method
//! response is a method-specific enum with variant `0 = ok` carrying the
//! method's ok payload and variant `1 = error` carrying [`PkgError`]
//! (PKR-6); variant indices are append-only and never recycle (PKR-7).
//! Desired inventory, serving, and installing are owner behavior and live
//! outside this crate.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bounds::PKG_MAX_INVENTORY;
use crate::id::PackageId;

/// Method name of inventory offers, deck to worker: request
/// [`InventoryRequest`], response [`InventoryResponse`].
pub const METHOD_INVENTORY: &str = "pkg.inventory";

/// Method name of package transfer, either direction: request
/// [`GetRequest`], response [`GetResponse`].
pub const METHOD_GET: &str = "pkg.get";

/// Request of `pkg.inventory` (PKR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryRequest {
    /// Package identifiers in the text form of PP-2 (PKR-4), at most
    /// `PKG_MAX_INVENTORY` entries (PKR-5).
    pub packages: Vec<String>,
}

impl InventoryRequest {
    /// The request offering `ids`.
    pub fn of(ids: &[PackageId]) -> Self {
        Self {
            packages: ids.iter().map(PackageId::to_string).collect(),
        }
    }

    /// Checks the encoded list length prefix of a `pkg.inventory` payload
    /// before any entry is decoded (PKR-19), so an over-bound list is never
    /// materialized.
    ///
    /// A payload without a readable prefix passes; canonical decoding then
    /// rejects it (PKR-8).
    ///
    /// # Errors
    ///
    /// [`PkgError::InvalidRequest`] when the prefix exceeds
    /// `PKG_MAX_INVENTORY` (PKR-5).
    pub fn precheck(payload: &[u8]) -> Result<(), PkgError> {
        match postcard::take_from_bytes::<u64>(payload) {
            Ok((len, _)) if len > PKG_MAX_INVENTORY as u64 => Err(PkgError::InvalidRequest),
            _ => Ok(()),
        }
    }

    /// The offered identifiers, in request order.
    ///
    /// # Errors
    ///
    /// [`PkgError::InvalidRequest`] when an entry breaks PKR-4 or the list
    /// breaks PKR-5.
    pub fn validate(&self) -> Result<Vec<PackageId>, PkgError> {
        if self.packages.len() > PKG_MAX_INVENTORY {
            return Err(PkgError::InvalidRequest);
        }
        self.packages
            .iter()
            .map(|text| PackageId::parse(text).map_err(|_| PkgError::InvalidRequest))
            .collect()
    }
}

/// Request of `pkg.get` (PKR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetRequest {
    /// Package identifier in the text form of PP-2 (PKR-4).
    pub id: String,
}

impl GetRequest {
    /// The request for `id`.
    pub fn of(id: &PackageId) -> Self {
        Self { id: id.to_string() }
    }

    /// The requested identifier.
    ///
    /// # Errors
    ///
    /// [`PkgError::InvalidRequest`] when `id` breaks PKR-4.
    pub fn validate(&self) -> Result<PackageId, PkgError> {
        PackageId::parse(&self.id).map_err(|_| PkgError::InvalidRequest)
    }
}

/// Response of `pkg.inventory`; the `ok` payload is unit with no bytes
/// after the variant tag (PKR-3, PKR-6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InventoryResponse {
    /// The worker recorded the inventory as desired (PP-44).
    Ok,
    /// Application-level rejection; desired inventory is unchanged
    /// (PKR-16).
    Error(PkgError),
}

/// Response of `pkg.get` (PKR-6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GetResponse {
    /// Canonical package bytes of exactly one whole package (PKR-10).
    Ok(Vec<u8>),
    /// Application-level rejection.
    Error(PkgError),
}

/// Application error of the `pkg` methods (PKR-9). Variant order is
/// normative byte-for-byte and append-only: `0 = unknown_package`,
/// `1 = invalid_request`, `2 = cache_full`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PkgError {
    /// The callee holds no such package, or a worker may not serve it
    /// (PP-50).
    UnknownPackage,
    /// A decodable request breaks PKR-4 or PKR-5.
    InvalidRequest,
    /// Caching the inventory's missing packages would exceed
    /// `PKG_MAX_CACHED_PACKAGES`.
    CacheFull,
}

/// Canonical-encoding failure of one `pkg` payload.
///
/// A malformed request resets the call stream and never produces a
/// [`PkgError`] response (PKR-8).
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PkgCodecError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
    #[error("encoding is not canonical postcard")]
    Decode,
}

impl PkgCodecError {
    /// Stable machine-readable code for logs and RPC failure reporting.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Decode => "pkg_rpc.decode",
        }
    }
}

/// Canonical postcard encoding of one `pkg` payload (PKR-1).
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_canonical<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}

/// Decodes one canonical `pkg` payload (PKR-1, PKR-8).
///
/// Canonicality is enforced by re-encoding and comparing bytes, so
/// trailing bytes and non-minimal varints fail like malformed bytes.
///
/// # Errors
///
/// [`PkgCodecError::Decode`] for malformed or non-canonical bytes.
pub fn decode_canonical<T>(bytes: &[u8]) -> Result<T, PkgCodecError>
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    let value: T = postcard::from_bytes(bytes).map_err(|_| PkgCodecError::Decode)?;
    if encode_canonical(&value) != bytes {
        return Err(PkgCodecError::Decode);
    }
    Ok(value)
}
