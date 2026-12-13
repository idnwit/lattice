//! The worker's outgoing `pkg.get` call and the shared incoming-request decode.

use bytes::Bytes;
use lattice_app_package::{
    GetRequest, GetResponse, METHOD_GET, PackageId, decode_canonical, encode_canonical,
};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{RpcConn, RpcError};
use serde::{Deserialize, Serialize};

use crate::error::FetchError;

/// Requests the bytes of `id` through `pkg.get`, unverified.
///
/// The worker passes them to its cache's verified install.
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
