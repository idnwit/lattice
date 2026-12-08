//! Typed app calls over a worker link (06-apps.md, Interface rule 3). Sans-IO.
//!
//! A [`LinkCaller`] is a [`Caller`] bound to one instance. It sends each encoded action with
//! the [`Resolver`] of its ticket on a bounded channel to the link owner, which owns the
//! [`CallQueue`] end, sends the queue ([`crate::WorkerLink::flush_calls`]) and resolves tickets
//! as `ActionResult`s arrive. No lock (architecture.md › Ownership: no locks).
//!
//! Rules:
//! - A call made while the link is down settles `NotConnected` at once: nothing was sent.
//! - A call made while [`CALL_QUEUE`] calls wait settles `NotConnected` at once too.
//! - When the link ends, queued calls settle `NotConnected` and calls in flight `Unknown`.
//!   A ticket never resends.

use std::collections::BTreeMap;

use lattice_app::{AppError, Caller, InstanceId, RawCallError, RawTicket, Resolver};
use lattice_sync_proto::{ActionId, Message};
use tokio::sync::mpsc::{
    self,
    error::{TryRecvError, TrySendError},
};

/// Calls one link holds unsent (06-apps.md, Interface rule 3a). TBD in the spec: the value.
pub(crate) const CALL_QUEUE: usize = 256;

/// Yields [`CallQueue::close`] grants a send that holds a permit. Such a send is one
/// `try_send` in progress on another thread: it never waits.
const CLOSE_SPINS: u32 = 10_000;

/// One call waiting to be sent.
#[derive(Debug)]
pub(crate) struct Outbound {
    pub(crate) iid: InstanceId,
    pub(crate) payload: Vec<u8>,
    pub(crate) resolver: Resolver,
}

/// Calls queued by [`LinkCaller`]s of one link: the link owner's end of a bounded channel.
#[derive(Debug)]
pub(crate) struct CallQueue {
    tx: mpsc::Sender<Outbound>,
    rx: mpsc::Receiver<Outbound>,
}

impl CallQueue {
    /// An open, empty queue.
    pub(crate) fn new() -> Self {
        let (tx, rx) = mpsc::channel(CALL_QUEUE);
        Self { tx, rx }
    }

    /// A caller for instance `iid` that queues here.
    pub(crate) fn caller(&self, iid: InstanceId) -> LinkCaller {
        LinkCaller {
            tx: self.tx.clone(),
            iid,
        }
    }

    /// Takes every queued call, oldest first.
    pub(crate) fn drain(&mut self) -> Vec<Outbound> {
        std::iter::from_fn(|| self.rx.try_recv().ok()).collect()
    }

    /// The link ended: queued calls settle `NotConnected`; later calls too.
    ///
    /// A `try_send` may hold a permit it has not pushed yet. Its call comes after the close,
    /// so this drains until the channel reports `Disconnected`, yielding up to
    /// [`CLOSE_SPINS`] times while such a send finishes.
    pub(crate) fn close(&mut self) {
        self.rx.close();
        let mut spins = 0;
        loop {
            match self.rx.try_recv() {
                Ok(call) => call.resolver.resolve(Err(RawCallError::NotConnected)),
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) if spins < CLOSE_SPINS => {
                    spins = spins.saturating_add(1);
                    std::thread::yield_now();
                }
                Err(TryRecvError::Empty) => {
                    tracing::debug!(
                        "call queue close: a send did not finish; its call settles Unknown"
                    );
                    return;
                }
            }
        }
    }
}

impl Drop for CallQueue {
    fn drop(&mut self) {
        self.close();
    }
}

/// Tickets of calls in flight, by action id.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    waiting: BTreeMap<ActionId, Resolver>,
}

impl Pending {
    /// Tracks a sent call.
    pub(crate) fn insert(&mut self, id: ActionId, resolver: Resolver) {
        self.waiting.insert(id, resolver);
    }

    /// Settles the ticket an `ActionResult` answers; other messages are ignored.
    pub(crate) fn on_message(&mut self, msg: &Message) {
        let Message::ActionResult {
            id,
            error,
            result,
            detail,
        } = msg
        else {
            return;
        };
        let Some(resolver) = self.waiting.remove(id) else {
            return;
        };
        resolver.resolve(match error {
            None => Ok(result.clone()),
            Some(code) => Err(RawCallError::Refused(AppError::from_wire(
                code.clone(),
                detail.clone(),
            ))),
        });
    }

    /// The link ended: every call in flight settles `Unknown` (its resolver drops).
    pub(crate) fn clear(&mut self) {
        self.waiting.clear();
    }
}

/// A [`Caller`] for one instance over a worker link. Cheap to clone.
///
/// Get one from [`crate::WorkerLink::caller`] and wrap it in a generated client:
/// `TerminalApiClient::new(link.caller(iid))`.
#[derive(Debug, Clone)]
pub struct LinkCaller {
    tx: mpsc::Sender<Outbound>,
    iid: InstanceId,
}

impl Caller for LinkCaller {
    /// Queues the call. A full queue or an ended link settles it `NotConnected` at once.
    fn call(&self, action: Vec<u8>) -> RawTicket {
        let (ticket, resolver) = RawTicket::pair();
        let call = Outbound {
            iid: self.iid,
            payload: action,
            resolver,
        };
        match self.tx.try_send(call) {
            Ok(()) => {}
            Err(TrySendError::Full(call)) => {
                tracing::debug!(iid = %self.iid, "call queue full: call refused");
                call.resolver.resolve(Err(RawCallError::NotConnected));
            }
            Err(TrySendError::Closed(call)) => {
                call.resolver.resolve(Err(RawCallError::NotConnected));
            }
        }
        ticket
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, reason = "tests index fixed vectors")]

    use super::*;

    fn result(id: u64, error: Option<&str>, result: Vec<u8>, detail: Vec<u8>) -> Message {
        Message::ActionResult {
            id: ActionId::new(id),
            error: error.map(str::to_owned),
            result,
            detail,
        }
    }

    #[test]
    fn queued_calls_resolve_from_their_action_results() {
        let mut queue = CallQueue::new();
        let caller = queue.caller(InstanceId::from_raw(3));
        let mut ok = caller.call(vec![1]);
        let mut refused = caller.call(vec![2]);
        let mut pending = Pending::default();
        for (n, call) in (1..).zip(queue.drain()) {
            assert_eq!(call.iid, InstanceId::from_raw(3));
            pending.insert(ActionId::new(n), call.resolver);
        }
        assert_eq!(ok.try_take(), None);
        pending.on_message(&result(2, Some("bad_size"), Vec::new(), vec![1]));
        pending.on_message(&result(1, None, vec![7], Vec::new()));
        pending.on_message(&result(9, None, Vec::new(), Vec::new()));
        assert_eq!(ok.try_take(), Some(Ok(vec![7])));
        let want = AppError::from_wire("bad_size".to_owned(), vec![1]);
        assert_eq!(refused.try_take(), Some(Err(RawCallError::Refused(want))));
    }

    #[test]
    fn link_end_settles_queued_not_connected_and_in_flight_unknown() {
        let mut queue = CallQueue::new();
        let caller = queue.caller(InstanceId::from_raw(1));
        let mut in_flight = caller.call(vec![1]);
        let mut pending = Pending::default();
        let sent = queue.drain().pop().unwrap();
        pending.insert(ActionId::new(1), sent.resolver);
        let mut queued = caller.call(vec![2]);
        queue.close();
        pending.clear();
        assert_eq!(in_flight.try_take(), Some(Err(RawCallError::Unknown)));
        assert_eq!(queued.try_take(), Some(Err(RawCallError::NotConnected)));
        let mut late = caller.call(vec![3]);
        assert_eq!(late.try_take(), Some(Err(RawCallError::NotConnected)));
    }

    #[test]
    fn a_call_on_a_full_queue_settles_not_connected() {
        let mut queue = CallQueue::new();
        let caller = queue.caller(InstanceId::from_raw(1));
        let mut queued: Vec<RawTicket> = (0..CALL_QUEUE).map(|_| caller.call(vec![1])).collect();
        let mut refused = caller.call(vec![2]);
        assert_eq!(refused.try_take(), Some(Err(RawCallError::NotConnected)));
        assert!(
            queued.iter_mut().all(|t| t.try_take().is_none()),
            "the queue holds them"
        );
        assert_eq!(queue.drain().len(), CALL_QUEUE);
        let mut room = caller.call(vec![3]);
        assert_eq!(room.try_take(), None, "draining makes room");
    }

    #[test]
    fn a_dropped_queue_never_leaves_a_caller_waiting() {
        let queue = CallQueue::new();
        let caller = queue.caller(InstanceId::from_raw(1));
        let mut queued = caller.call(vec![1]);
        drop(queue);
        assert_eq!(queued.try_take(), Some(Err(RawCallError::NotConnected)));
        let mut late = caller.call(vec![2]);
        assert_eq!(late.try_take(), Some(Err(RawCallError::NotConnected)));
    }

    #[test]
    fn close_waits_for_a_send_that_holds_a_permit() {
        let mut queue = CallQueue::new();
        let tx = queue.tx.clone();
        let permit = tx.clone().try_reserve_owned().unwrap();
        let (mut ticket, resolver) = RawTicket::pair();
        let late = std::thread::spawn(move || {
            while !tx.is_closed() {
                std::thread::yield_now();
            }
            permit.send(Outbound {
                iid: InstanceId::from_raw(1),
                payload: vec![1],
                resolver,
            });
        });
        queue.close();
        late.join().unwrap();
        assert_eq!(ticket.try_take(), Some(Err(RawCallError::NotConnected)));
    }
}
