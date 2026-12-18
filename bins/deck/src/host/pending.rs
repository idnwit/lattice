//! Shared nonblocking call receiver wrapper and map helpers for host-tracked
//! platform RPCs.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};

use lattice_deck_model::WorkerId;
use lattice_deck_session::{CallReceiver, PlatformOutcome};

/// One in-flight platform RPC call of the host.
pub(super) struct PendingCall<T, E> {
    reply: CallReceiver<T, E>,
    done: Option<PlatformOutcome<T, E>>,
}

impl<T, E> PendingCall<T, E> {
    pub(super) fn new(reply: CallReceiver<T, E>) -> Self {
        Self { reply, done: None }
    }

    /// Polls the call receiver; a closed receiver is an unknown
    /// transport-class outcome, never proof the action did not apply.
    pub(super) fn poll(&mut self, cx: &mut TaskContext<'_>) -> bool {
        if self.done.is_some() {
            return true;
        }
        match Pin::new(&mut self.reply).poll(cx) {
            Poll::Ready(Ok(outcome)) => {
                self.done = Some(outcome);
                true
            }
            Poll::Ready(Err(_closed)) => {
                self.done = Some(PlatformOutcome::Transport);
                true
            }
            Poll::Pending => false,
        }
    }

    pub(super) fn take_done(&mut self) -> Option<PlatformOutcome<T, E>> {
        self.done.take()
    }
}

/// Polls every pending call in `map`.
pub(super) fn poll_map<K, T, E>(
    map: &mut BTreeMap<K, PendingCall<T, E>>,
    task: &mut TaskContext<'_>,
) -> bool {
    let mut ready = false;
    for pending in map.values_mut() {
        ready |= pending.poll(task);
    }
    ready
}

/// Removes and returns every finished `(key, outcome)` pair in `map`.
pub(super) fn take_ready<K: Clone + Ord, T, E>(
    map: &mut BTreeMap<K, PendingCall<T, E>>,
) -> Vec<(K, PlatformOutcome<T, E>)> {
    let ready: Vec<(K, PlatformOutcome<T, E>)> = map
        .iter_mut()
        .filter_map(|(key, pending)| pending.take_done().map(|outcome| (key.clone(), outcome)))
        .collect();
    for (key, _) in &ready {
        map.remove(key);
    }
    ready
}

/// Removes and returns every in-flight sub-key owned by `worker`.
pub(super) fn take_worker_keys<K: Clone + Ord, T, E>(
    map: &mut BTreeMap<(WorkerId, K), PendingCall<T, E>>,
    worker: &WorkerId,
) -> Vec<K> {
    let keys: Vec<(WorkerId, K)> = map
        .keys()
        .filter(|(owner, _)| owner == worker)
        .cloned()
        .collect();
    let mut removed = Vec::with_capacity(keys.len());
    for key in keys {
        if map.remove(&key).is_some() {
            removed.push(key.1);
        }
    }
    removed
}
