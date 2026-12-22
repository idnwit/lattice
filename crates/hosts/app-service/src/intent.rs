//! App intent RPC handler and its bounded queue toward the service owner.

use bytes::Bytes;
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::{MethodRouter, RpcError};
use tokio::sync::{mpsc, oneshot};

/// Dot-boundary method prefix of every app intent (PM-7).
pub(crate) const APP_METHOD_PREFIX: &str = "app";

/// Capacity of the intent queue from RPC handlers to the service owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space (`send().await`), so transport reads slow down
/// instead of memory growing.
pub(crate) const APP_INTENT_QUEUE_LEN: usize = 64;

/// One app intent call waiting for the service owner.
pub(crate) struct IntentRequest {
    pub(crate) method: String,
    pub(crate) payload: Bytes,
    /// Canonical response bytes, or `None` to reset the call.
    pub(crate) reply: oneshot::Sender<Option<Bytes>>,
    /// From an intent channel: a full instance FIFO holds it instead of
    /// resetting it (WH-116).
    pub(crate) streamed: bool,
}

/// Registers the `app` unary prefix handler on `router`.
///
/// The handler forwards the full method and the raw request payload to the
/// service owner and answers with the canonical `IntentResult` bytes. Every
/// outcome without a result resets the call stream (PM-9, WH-14): the
/// `UnknownMethod` error stays local to the dispatcher, the wire sees only the
/// reset.
pub(crate) fn register_handler<S>(router: &mut MethodRouter<S>, sender: mpsc::Sender<IntentRequest>)
where
    S: ReliableSendStream + 'static,
{
    router.register_unary_prefix(APP_METHOD_PREFIX, move |method: String, payload: Bytes| {
        let sender = sender.clone();
        async move {
            let (reply, response) = oneshot::channel();
            let request = IntentRequest {
                method: method.clone(),
                payload,
                reply,
                streamed: false,
            };
            if sender.send(request).await.is_err() {
                return Err(RpcError::UnknownMethod(method));
            }
            match response.await {
                Ok(Some(bytes)) => Ok(bytes),
                Ok(None) | Err(_) => Err(RpcError::UnknownMethod(method)),
            }
        }
    });
}
