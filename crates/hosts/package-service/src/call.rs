//! Outgoing `pkg` calls and the shared incoming-request decode.

use bytes::Bytes;
use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, METHOD_GET, METHOD_INVENTORY,
    Package, PackageId, decode_canonical, encode_canonical,
};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{RpcConn, RpcError};
use serde::{Deserialize, Serialize};

use crate::error::FetchError;

/// Offers `request` through `pkg.inventory` (PP-12, PP-43).
///
/// # Errors
///
/// [`FetchError::Rejected`] for a worker `error` answer, otherwise the call
/// or decode failure.
pub async fn offer_inventory<C: ReliableConn>(
    conn: &RpcConn<C>,
    request: &InventoryRequest,
) -> Result<(), FetchError> {
    let bytes = conn
        .unary_call_bytes(METHOD_INVENTORY, &encode_canonical(request))
        .await?;
    match decode_canonical(&bytes)? {
        InventoryResponse::Ok => Ok(()),
        InventoryResponse::Error(error) => Err(FetchError::Rejected(error)),
    }
}

/// Requests the bytes of `id` through `pkg.get`, unverified.
///
/// The worker passes them to its cache's verified install; a deck uses
/// [`fetch_verified`] instead.
///
/// # Errors
///
/// [`FetchError::Rejected`] for an `error` answer, otherwise the call or
/// decode failure.
pub(crate) async fn fetch_package<C: ReliableConn>(
    conn: &RpcConn<C>,
    id: &PackageId,
) -> Result<Vec<u8>, FetchError> {
    let bytes = conn
        .unary_call_bytes(METHOD_GET, &encode_canonical(&GetRequest::of(id)))
        .await?;
    match decode_canonical(&bytes)? {
        GetResponse::Ok(package) => Ok(package),
        GetResponse::Error(error) => Err(FetchError::Rejected(error)),
    }
}

/// Fetches the package `id` from a worker by hash and verifies it before
/// use (PP-23, PP-49, PKR-12).
///
/// # Errors
///
/// Any [`fetch_package`] failure, or [`FetchError::Invalid`] when the bytes
/// fail PP-14 or PP-37; the caller then renders the unavailable
/// placeholder (PP-48).
pub async fn fetch_verified<C: ReliableConn>(
    conn: &RpcConn<C>,
    id: &PackageId,
) -> Result<Package, FetchError> {
    let bytes = fetch_package(conn, id).await?;
    Ok(Package::decode_verified(&bytes, id)?)
}

/// Decodes one incoming request payload.
///
/// A payload that fails canonical decoding becomes a handler error, so the
/// dispatcher resets the call stream and no `PkgError` is sent (PKR-8).
pub(crate) fn decode_request<T>(payload: &Bytes) -> Result<T, RpcError>
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    decode_canonical(payload).map_err(|_| RpcError::InvalidState {
        operation: "pkg request decode",
    })
}

/// Encodes one outgoing response payload.
pub(crate) fn encode_response<T: Serialize>(response: &T) -> Bytes {
    Bytes::from(encode_canonical(response))
}
