//! `instance.create` and `instance.close` handlers and their owner side
//! (`docs/specs/app_sdk/00-instance-rpc.md`).

use std::num::NonZeroU64;

use bytes::Bytes;
use lattice_app_host::{AppHost, CloseError, CloseRefusal, CreateError, CreateRefusal};
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::{MethodRouter, RpcError};
use lattice_workspace::{
    InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest, InstanceCreateResponse,
    InstanceError, InstanceId, METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE, decode_canonical,
    encode_canonical,
};
use tokio::sync::{mpsc, oneshot};

/// Capacity of the instance call queue from RPC handlers to the owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space (`send().await`).
pub(crate) const INSTANCE_RPC_QUEUE_LEN: usize = 16;

/// Random draws one `instance.create` may spend on `iid` collisions.
///
/// 128 random bits collide with one of at most `IDIR_MAX_INSTANCES` ids
/// with negligible odds, so a repeated collision means a broken entropy
/// source; the call then resets as a callee failure (RPC-19).
const MAX_IID_DRAWS: usize = 4;

/// Bytes drawn per create attempt: a 128-bit `iid` (ID-25) and a 64-bit
/// state-stream incarnation (SP-73).
const DRAW_BYTES: usize = 24;

/// Fills the buffer with fresh random bytes; `false` when the source failed.
///
/// Incarnations come from this source, so it must be random, never a
/// per-process counter (SP-73).
pub type Entropy = Box<dyn FnMut(&mut [u8]) -> bool + Send>;

/// The operating-system random source.
pub(crate) fn os_entropy() -> Entropy {
    Box::new(|out| getrandom::fill(out).is_ok())
}

/// One decoded instance call.
pub(crate) enum InstanceCall {
    Create(InstanceCreateRequest),
    Close(InstanceCloseRequest),
}

/// One instance call waiting for the service owner.
pub(crate) struct InstanceRequest {
    pub(crate) call: InstanceCall,
    /// Canonical response bytes, or `None` to reset the call.
    pub(crate) reply: oneshot::Sender<Option<Bytes>>,
}

/// Registers `instance.create` and `instance.close` on `router`.
///
/// A request that is not canonical postcard of the method's record resets
/// the call before it reaches the owner (IR-9).
pub(crate) fn register_handlers<S>(
    router: &mut MethodRouter<S>,
    sender: &mpsc::Sender<InstanceRequest>,
) where
    S: ReliableSendStream + 'static,
{
    let create = sender.clone();
    router.register_unary(METHOD_INSTANCE_CREATE, move |payload: Bytes| {
        let decoded = decode_canonical(&payload).map(InstanceCall::Create);
        forward(create.clone(), METHOD_INSTANCE_CREATE, decoded.ok())
    });
    let close = sender.clone();
    router.register_unary(METHOD_INSTANCE_CLOSE, move |payload: Bytes| {
        let decoded = decode_canonical(&payload).map(InstanceCall::Close);
        forward(close.clone(), METHOD_INSTANCE_CLOSE, decoded.ok())
    });
}

/// Hands one decoded call to the owner and awaits its answer. Every
/// outcome without response bytes resets the call stream.
async fn forward(
    sender: mpsc::Sender<InstanceRequest>,
    method: &'static str,
    call: Option<InstanceCall>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(method.to_owned());
    let call = call.ok_or_else(reset)?;
    let (reply, response) = oneshot::channel();
    sender
        .send(InstanceRequest { call, reply })
        .await
        .map_err(|_| reset())?;
    response.await.ok().flatten().ok_or_else(reset)
}

/// Creates one pane-mode instance (IR-11) and returns the response, or
/// `None` when the call must reset: a host failure left no instance, or the
/// entropy source failed (RPC-19).
pub(crate) fn create(
    host: &mut AppHost,
    request: &InstanceCreateRequest,
    entropy: &mut Entropy,
) -> Option<InstanceCreateResponse> {
    for _ in 0..MAX_IID_DRAWS {
        let (random, incarnation) = draw(entropy)?;
        let Some(incarnation) = NonZeroU64::new(incarnation) else {
            continue;
        };
        let created =
            host.create_pane_instance(&request.app, &request.project, random, incarnation);
        let error = match created {
            Ok(iid) => return Some(InstanceCreateResponse::Ok(iid.as_str().to_owned())),
            Err(CreateError::Refused(CreateRefusal::IidTaken)) => continue,
            Err(CreateError::Refused(CreateRefusal::UnknownApp)) => InstanceError::UnknownApp,
            Err(CreateError::Refused(CreateRefusal::NotPaneMode)) => InstanceError::NotPaneMode,
            Err(CreateError::Refused(CreateRefusal::UnknownProject)) => {
                InstanceError::UnknownProject
            }
            Err(CreateError::Refused(CreateRefusal::LimitReached)) => InstanceError::LimitReached,
            Err(CreateError::Host(_)) => return None,
        };
        return Some(InstanceCreateResponse::Error(error));
    }
    None
}

/// Commits the close of one pane-mode instance (IR-13, IR-16) and returns
/// the response plus the instance to finish once the answer is released
/// (IR-17). A failed `closing` commit leaves the instance unchanged and
/// resets the call (`None`, RPC-19).
pub(crate) fn begin_close(
    host: &mut AppHost,
    request: &InstanceCloseRequest,
) -> (Option<InstanceCloseResponse>, Option<InstanceId>) {
    let refused = |error| (Some(InstanceCloseResponse::Error(error)), None);
    match host.begin_pane_close(&request.iid) {
        Ok(iid) => (Some(InstanceCloseResponse::Ok), Some(iid)),
        Err(CloseError::Refused(CloseRefusal::UnknownInstance)) => {
            refused(InstanceError::UnknownInstance)
        }
        Err(CloseError::Refused(CloseRefusal::NotPaneMode)) => refused(InstanceError::NotPaneMode),
        Err(CloseError::Host(_)) => (None, None),
    }
}

/// Answers one instance call: commits, routes the commit, releases the
/// answer, then finishes an accepted close (IR-16, IR-17).
///
/// The answer is always released and an accepted close always finishes,
/// even when `route` fails; the first routing error is returned afterwards,
/// so no instance is left in phase `closing`.
pub(crate) fn settle<E>(
    host: &mut AppHost,
    entropy: &mut Entropy,
    request: InstanceRequest,
    mut route: impl FnMut(&mut AppHost) -> Result<(), E>,
) -> Result<(), E> {
    let (response, finish) = match request.call {
        InstanceCall::Create(call) => {
            let response = create(host, &call, entropy);
            (response.map(|ok| encode_canonical(&ok)), None)
        }
        InstanceCall::Close(call) => {
            let (response, finish) = begin_close(host, &call);
            (response.map(|ok| encode_canonical(&ok)), finish)
        }
    };
    let routed = route(host);
    // A dropped receiver means the caller cancelled; the commit stands.
    drop(request.reply.send(response.map(Bytes::from)));
    let Some(iid) = finish else {
        return routed;
    };
    if host.pane_instance_uses_process(iid.as_str()) {
        // Process-using closes wait for the runtime's daemon close/wait/drop
        // before finish_close removes the directory record (PR-29, PR-30).
        return routed;
    }
    // The answer already went out; a failed removal commit queues the
    // pending close on the host for the runtime to retry.
    drop(host.finish_close(&iid));
    let finished = route(host);
    routed.and(finished)
}

/// Draws one random `iid` and one incarnation candidate; `None` when the
/// entropy source failed.
fn draw(entropy: &mut Entropy) -> Option<([u8; 16], u64)> {
    let mut bytes = [0_u8; DRAW_BYTES];
    if !entropy(&mut bytes) {
        return None;
    }
    let (iid, rest) = bytes.split_first_chunk::<16>()?;
    let incarnation = rest.first_chunk::<8>()?;
    Some((*iid, u64::from_le_bytes(*incarnation)))
}

#[cfg(test)]
mod tests;
