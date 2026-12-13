//! Explicit driver futures the caller runs on the executor of its choice.

use std::future::Future;
use std::pin::Pin;

use lattice_deck_bridge::AppIntent;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_wasm_runtime::decode_intent_result;
use tokio::sync::oneshot;

use crate::link::LinkSlot;
use crate::queue::CallOutcome;

/// One driver future produced by the session: a sync channel driver or one
/// intent call. Run every task to completion on any executor.
pub type DeckTask = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// Opens one fresh sync channel; the link reaches the session, the driver
/// keeps serving inside the task until the channel ends.
pub(crate) fn open_link<C>(rpc: RpcConn<C>) -> (LinkSlot, DeckTask)
where
    C: ReliableConn + Sync + 'static,
{
    let (opened, link) = oneshot::channel::<ReplicaLink>();
    let task: DeckTask = Box::pin(async move {
        // A failed open drops `opened`; the session sees a closed link.
        let Ok((driver, link)) = open_replica_channel(&rpc).await else {
            return;
        };
        if opened.send(link).is_err() {
            return;
        }
        // The end is observed by the link owner through `ChannelClosed`.
        drop(driver.serve().await);
    });
    (LinkSlot::Opening(link), task)
}

/// Sends one intent as a raw one-shot call and reports its outcome.
pub(crate) fn call_intent<C>(
    rpc: RpcConn<C>,
    intent: &AppIntent,
) -> (oneshot::Receiver<CallOutcome>, DeckTask)
where
    C: ReliableConn + Sync + 'static,
{
    let (reply, outcome) = oneshot::channel();
    let method = intent.method().to_owned();
    let payload = intent.payload().to_vec();
    let task: DeckTask = Box::pin(async move {
        let result = match rpc.unary_call_bytes(&method, &payload).await {
            Ok(bytes) => {
                decode_intent_result(&bytes).map_or(CallOutcome::Reset, CallOutcome::Answered)
            }
            Err(_) => CallOutcome::Reset,
        };
        // A dropped receiver means the instance was detached (WH-50).
        drop(reply.send(result));
    });
    (outcome, task)
}
