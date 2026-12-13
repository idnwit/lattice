//! Viewer package fetches of one worker connection (PP-49, PP-66..69) and
//! the inventory offer (PP-12).

use std::collections::BTreeSet;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, METHOD_GET, METHOD_INVENTORY, Package, PackageId,
    decode_canonical, encode_canonical,
};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use tokio::sync::oneshot;

use crate::task::DeckTask;

/// A fetch result: the verified package, or `None` for any failure.
type Fetched = Option<Package>;

/// The single fetch in flight.
struct InFlight {
    id: PackageId,
    reply: oneshot::Receiver<Fetched>,
    /// The reply once received; a dropped task counts as a failure.
    done: Option<Fetched>,
}

impl InFlight {
    fn poll_done(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.is_none() {
            let Poll::Ready(reply) = std::pin::Pin::new(&mut self.reply).poll(cx) else {
                return Poll::Pending;
            };
            self.done = Some(reply.ok().flatten());
        }
        Poll::Ready(())
    }
}

/// Missing packages of one connection: waiting, in flight, or failed.
///
/// Each package is fetched at most once per connection (PP-67) and one at
/// a time (PP-66); a failure is final for the connection (PP-69).
#[derive(Default)]
pub(crate) struct Fetches {
    waiting: BTreeSet<PackageId>,
    in_flight: Option<InFlight>,
    failed: BTreeSet<PackageId>,
}

impl Fetches {
    /// Whether a fetch of `id` failed on this connection.
    pub(crate) fn failed(&self, id: &PackageId) -> bool {
        self.failed.contains(id)
    }

    /// Asks for `id` unless it is already waiting, in flight, or failed.
    pub(crate) fn request(&mut self, id: PackageId) {
        let in_flight = self.in_flight.as_ref().is_some_and(|fetch| fetch.id == id);
        if !in_flight && !self.failed.contains(&id) {
            self.waiting.insert(id);
        }
    }

    /// The next package to fetch, only while none is in flight.
    pub(crate) fn next(&mut self) -> Option<PackageId> {
        if self.in_flight.is_some() {
            return None;
        }
        self.waiting.pop_first()
    }

    /// Marks the fetch of `id` as in flight.
    pub(crate) fn start(&mut self, id: PackageId, reply: oneshot::Receiver<Fetched>) {
        self.in_flight = Some(InFlight {
            id,
            reply,
            done: None,
        });
    }

    /// Takes the finished fetch; a failure is recorded as final (PP-69).
    pub(crate) fn take_finished(&mut self) -> Option<Fetched> {
        let in_flight = self.in_flight.as_mut()?;
        if in_flight.poll_done(&mut Context::from_waker(Waker::noop())) == Poll::Pending {
            return None;
        }
        let done = self.in_flight.take()?;
        let fetched = done.done.flatten();
        if fetched.is_none() {
            self.failed.insert(done.id);
        }
        Some(fetched)
    }

    /// Ready when the fetch in flight has finished.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        match self.in_flight.as_mut() {
            Some(in_flight) => in_flight.poll_done(cx),
            None => Poll::Pending,
        }
    }
}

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
        GetResponse::Ok(package) => Package::decode_verified(&package, &id).ok(),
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

#[cfg(test)]
mod tests {
    use lattice_app_package::PackageId;
    use tokio::sync::oneshot;

    use super::Fetches;

    fn id(seed: &str) -> PackageId {
        PackageId::of_bytes(seed.as_bytes())
    }

    #[test]
    fn one_fetch_at_a_time_and_each_package_once_pp_66_pp_67() {
        let mut fetches = Fetches::default();
        fetches.request(id("a"));
        fetches.request(id("a"));
        fetches.request(id("b"));
        let first = fetches.next().expect("first");
        let (reply, done) = oneshot::channel();
        fetches.start(first, done);
        fetches.request(first);
        assert_eq!(fetches.next(), None, "case=pp-66-one-in-flight");
        assert!(fetches.take_finished().is_none(), "case=still-in-flight");
        reply.send(None).expect("receiver alive");
        assert_eq!(fetches.take_finished(), Some(None), "case=failed");
        assert!(fetches.failed(&first), "case=pp-69-final");
        let second = fetches.next().expect("second");
        assert_ne!(second, first, "case=pp-67-once");
        assert_eq!(fetches.next(), None, "case=no-third");
    }

    #[test]
    fn a_dropped_fetch_task_is_a_failure_pp_69() {
        let mut fetches = Fetches::default();
        fetches.request(id("a"));
        let next = fetches.next().expect("next");
        let (reply, done) = oneshot::channel();
        fetches.start(next, done);
        drop(reply);
        assert_eq!(fetches.take_finished(), Some(None), "case=dropped");
        fetches.request(next);
        assert_eq!(fetches.next(), None, "case=not-requested-again");
    }
}
