//! The single-owner worker binding of [`WorkerPackages`] to `pkg` RPC.

use std::future::Future;
use std::time::Instant;

use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, METHOD_GET, METHOD_INVENTORY,
    PackageId,
};
use lattice_link_contract::NodeId;
use lattice_package_cache::PackageStore;
use lattice_reliable_contract::{ReliableConn, ReliableSendStream};
use lattice_rpc::{MethodRouter, RpcConn, RpcError};
use tokio::sync::{mpsc, oneshot};

use crate::call::{decode_request, encode_response, fetch_package};
use crate::error::FetchError;
use crate::worker::core::{Fetch, FetchOutcome, WorkerPackages};

/// Capacity of the request queue from `pkg` handlers to the owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space (`send().await`).
const PKG_REQUEST_QUEUE_LEN: usize = 16;

/// Capacity of the fetch-result queue; the core keeps one fetch in flight.
const PKG_RESULT_QUEUE_LEN: usize = 1;

/// One `pkg` call waiting for the owner.
enum Request {
    Inventory {
        source: NodeId,
        request: InventoryRequest,
        reply: oneshot::Sender<InventoryResponse>,
    },
    Get {
        request: GetRequest,
        reply: oneshot::Sender<GetResponse>,
    },
}

/// One finished fetch waiting for the owner.
struct FetchResult {
    fetch: Fetch,
    result: Result<Vec<u8>, FetchError>,
}

enum Work {
    Request(Request),
    Result(FetchResult),
}

/// Work performed by one [`PackageService::pump`].
#[derive(Debug, Default)]
pub struct PkgPump {
    /// `pkg.inventory` and `pkg.get` calls answered.
    pub answered: usize,
    /// Fetch results applied, with what each did to the cache.
    pub outcomes: Vec<(PackageId, FetchOutcome)>,
    /// The fetch to start now through [`PackageService::fetch_task`] on the
    /// connection to [`Fetch::source`].
    pub fetch: Option<Fetch>,
}

/// Worker binding of [`WorkerPackages`] to `pkg.inventory` and `pkg.get`.
///
/// One owner holds the service and calls [`Self::pump`] after
/// [`Self::ready`] resolves. Handlers and fetch tasks reach it only through
/// bounded queues.
pub struct PackageService<S> {
    core: WorkerPackages<S>,
    requests: mpsc::Receiver<Request>,
    request_sender: mpsc::Sender<Request>,
    results: mpsc::Receiver<FetchResult>,
    result_sender: mpsc::Sender<FetchResult>,
    pending: Option<Work>,
}

impl<S: PackageStore> PackageService<S> {
    /// Wraps a provisioning core.
    pub fn new(core: WorkerPackages<S>) -> Self {
        let (request_sender, requests) = mpsc::channel(PKG_REQUEST_QUEUE_LEN);
        let (result_sender, results) = mpsc::channel(PKG_RESULT_QUEUE_LEN);
        Self {
            core,
            requests,
            request_sender,
            results,
            result_sender,
            pending: None,
        }
    }

    /// The provisioning core.
    pub const fn core(&self) -> &WorkerPackages<S> {
        &self.core
    }

    /// Mutably borrows the core, for example to set the selected packages.
    pub fn core_mut(&mut self) -> &mut WorkerPackages<S> {
        &mut self.core
    }

    /// Registers `pkg.inventory` and `pkg.get` on the router of the
    /// connection to `source`, the deck those calls come from.
    pub fn register<T>(&self, router: &mut MethodRouter<T>, source: NodeId)
    where
        T: ReliableSendStream + 'static,
    {
        let sender = self.request_sender.clone();
        router.register_unary(METHOD_INVENTORY, move |payload| {
            // PKR-19: an over-bound list prefix answers before any decode.
            let early = InventoryRequest::precheck(&payload).err();
            let decoded = decode_request::<InventoryRequest>(&payload);
            let sender = sender.clone();
            async move {
                if let Some(error) = early {
                    return Ok(encode_response(&InventoryResponse::Error(error)));
                }
                let (reply, answer) = oneshot::channel();
                let request = decoded?;
                submit(
                    &sender,
                    Request::Inventory {
                        source,
                        request,
                        reply,
                    },
                )
                .await?;
                answered(answer.await)
            }
        });
        let sender = self.request_sender.clone();
        router.register_unary(METHOD_GET, move |payload| {
            let decoded = decode_request::<GetRequest>(&payload);
            let sender = sender.clone();
            async move {
                let (reply, answer) = oneshot::channel();
                let request = decoded?;
                submit(&sender, Request::Get { request, reply }).await?;
                answered(answer.await)
            }
        });
    }

    /// The task performing `fetch` over `conn`, the connection to
    /// [`Fetch::source`]; run it on the caller's executor.
    ///
    /// Its result reaches the owner through the next [`Self::pump`].
    pub fn fetch_task<C>(
        &self,
        conn: RpcConn<C>,
        fetch: Fetch,
    ) -> impl Future<Output = ()> + use<C, S>
    where
        C: ReliableConn,
    {
        let mut guard = FetchGuard {
            sender: Some(self.result_sender.clone()),
            fetch,
        };
        async move {
            let result = fetch_package(&conn, &fetch.id()).await;
            if let Some(sender) = guard.sender.clone() {
                // The service holds a receiver while it lives; a closed
                // queue means the owner is gone and the result has no
                // reader.
                drop(sender.send(FetchResult { fetch, result }).await);
            }
            guard.disarm();
        }
    }

    /// Answers queued calls, applies fetch results, expires the fetch in
    /// flight at `now` (PKR-17), and plans the next fetch.
    ///
    /// It never awaits, but it does synchronous cache I/O: a served
    /// `pkg.get` reads up to `MAX_PACKAGE_BYTES`, and an install writes and
    /// fsyncs one package. `lattice-package-cache` is synchronous by design
    /// and this service owns no executor, so the owner calls `pump` from a
    /// context allowed to block, such as a dedicated owner thread, never on
    /// a shared async worker thread.
    ///
    /// At most `PKG_REQUEST_QUEUE_LEN` calls are answered per pump; more
    /// stay queued and keep [`Self::ready`] resolved.
    pub fn pump(&mut self, now: Instant) -> PkgPump {
        let mut pump = PkgPump::default();
        while let Some(work) = self.next_work(pump.answered) {
            match work {
                Work::Request(request) => {
                    self.answer(request);
                    pump.answered = pump.answered.saturating_add(1);
                }
                Work::Result(FetchResult { fetch, result }) => {
                    let outcome = self.core.fetched(fetch, result);
                    pump.outcomes.push((fetch.id(), outcome));
                }
            }
        }
        pump.outcomes.extend(self.core.expire(now));
        pump.fetch = self.core.next_fetch(now);
        pump
    }

    /// Resolves when [`Self::pump`] has work: a queued call, a fetch result,
    /// or the deadline of the fetch in flight (PKR-17). Needs a tokio timer.
    ///
    /// Cancel-safe.
    pub async fn ready(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let deadline = self.core.deadline();
        let expiry = async move {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
                None => std::future::pending().await,
            }
        };
        // The service holds a sender of each queue, so neither reports
        // closed.
        tokio::select! {
            biased;
            result = self.results.recv() => self.pending = result.map(Work::Result),
            request = self.requests.recv() => self.pending = request.map(Work::Request),
            () = expiry => {}
        }
    }

    /// Closes the service and returns its core.
    pub fn into_core(self) -> WorkerPackages<S> {
        self.core
    }

    fn answer(&mut self, request: Request) {
        // A dropped receiver means the caller cancelled; the call's effect
        // on the desired inventory stands.
        match request {
            Request::Inventory {
                source,
                request,
                reply,
            } => drop(reply.send(self.core.inventory(source, &request))),
            Request::Get { request, reply } => drop(reply.send(self.core.get(&request))),
        }
    }

    fn next_work(&mut self, answered: usize) -> Option<Work> {
        if let Some(work) = self.pending.take() {
            return Some(work);
        }
        if let Ok(result) = self.results.try_recv() {
            return Some(Work::Result(result));
        }
        if answered >= PKG_REQUEST_QUEUE_LEN {
            return None;
        }
        self.requests.try_recv().ok().map(Work::Request)
    }
}

/// Reports [`FetchError::Abandoned`] when a fetch task drops before its
/// result is queued, so its slot never stays in flight.
struct FetchGuard {
    /// `None` once the task queued its own result.
    sender: Option<mpsc::Sender<FetchResult>>,
    fetch: Fetch,
}

impl FetchGuard {
    /// The task queued its own result; dropping reports nothing.
    fn disarm(&mut self) {
        self.sender = None;
    }
}

impl Drop for FetchGuard {
    fn drop(&mut self) {
        let Some(sender) = self.sender.take() else {
            return;
        };
        let abandoned = FetchResult {
            fetch: self.fetch,
            result: Err(FetchError::Abandoned),
        };
        match sender.try_send(abandoned) {
            Ok(()) => {}
            // A full queue holds another result; the fetch then fails at
            // its deadline instead (PKR-17).
            Err(mpsc::error::TrySendError::Full(_)) => {}
            // The owner is gone; nothing is left to free.
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }
}

/// Hands one call to the owner; a gone owner resets the call.
async fn submit(sender: &mpsc::Sender<Request>, request: Request) -> Result<(), RpcError> {
    sender
        .send(request)
        .await
        .map_err(|_| RpcError::InvalidState {
            operation: "pkg service gone",
        })
}

/// Encodes the owner's answer; a dropped answer resets the call.
fn answered<T: serde::Serialize>(
    answer: Result<T, oneshot::error::RecvError>,
) -> Result<bytes::Bytes, RpcError> {
    answer
        .map(|response| encode_response(&response))
        .map_err(|_| RpcError::InvalidState {
            operation: "pkg service gone",
        })
}
