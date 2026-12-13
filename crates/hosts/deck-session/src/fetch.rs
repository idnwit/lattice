//! The viewer `pkg.get` call (PP-49, PP-68) and the inventory offer
//! (PP-12, PP-58).

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, METHOD_GET, METHOD_INVENTORY, Package, PackageId,
    decode_canonical, encode_canonical,
};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use tokio::sync::oneshot;

use crate::task::DeckTask;

/// A fetch result: the verified package and its canonical byte length, or
/// `None` for any failure.
pub(crate) type Fetched = Option<(Package, usize)>;

/// Fetches `id` through `pkg.get` and verifies it per PKR-12; `deadline`
/// fails the fetch when it resolves first (PP-68).
pub(crate) fn fetch_package<C>(
    rpc: RpcConn<C>,
    id: PackageId,
    deadline: DeckTask,
) -> (oneshot::Receiver<Fetched>, DeckTask)
where
    C: ReliableConn + Sync + 'static,
{
    let (reply, fetched) = oneshot::channel();
    let task: DeckTask = Box::pin(async move {
        let mut call = pin!(get_verified(&rpc, id));
        let mut deadline = deadline;
        let result = poll_fn(|cx| {
            if let Poll::Ready(result) = call.as_mut().poll(cx) {
                return Poll::Ready(result);
            }
            // Dropping the call at the deadline resets its stream (RPC-6).
            deadline.as_mut().poll(cx).map(|()| None)
        })
        .await;
        // A dropped receiver means the session ended.
        drop(reply.send(result));
    });
    (fetched, task)
}

/// One `pkg.get` call whose bytes pass PP-14 and PP-37 before use.
async fn get_verified<C: ReliableConn>(rpc: &RpcConn<C>, id: PackageId) -> Fetched {
    let request = encode_canonical(&GetRequest::of(&id));
    let bytes = rpc.unary_call_bytes(METHOD_GET, &request).await.ok()?;
    match decode_canonical(&bytes).ok()? {
        GetResponse::Ok(bytes) => {
            let package = Package::decode_verified(&bytes, &id).ok()?;
            Some((package, bytes.len()))
        }
        GetResponse::Error(_) => None,
    }
}

/// Offers the embedded packages through `pkg.inventory` (PP-12, PP-58).
pub(crate) fn offer_inventory<C>(rpc: RpcConn<C>, embedded: &[PackageId]) -> DeckTask
where
    C: ReliableConn + Sync + 'static,
{
    let request = encode_canonical(&InventoryRequest::of(embedded));
    Box::pin(async move {
        // The deck has no reaction to a refused or failed offer: worker
        // provisioning retry is an open PKR question.
        drop(rpc.unary_call_bytes(METHOD_INVENTORY, &request).await);
    })
}
