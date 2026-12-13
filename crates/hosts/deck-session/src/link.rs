//! One replica link slot: opening, pumpable, parked in its wakeup, or closed.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use lattice_sync_channel::ReplicaLink;
use lattice_sync_replica::{ReplicaInput, ReplicaOutput};
use tokio::sync::oneshot;

type Parked = Pin<Box<dyn Future<Output = ReplicaLink>>>;

/// Replica side of one sync channel as held by the session owner.
///
/// While the owner waits, the link lives inside its own `ready()` future so
/// that future's wakeup registration survives between polls.
pub(crate) enum LinkSlot {
    /// The open task has not delivered the link yet.
    Opening(oneshot::Receiver<ReplicaLink>),
    /// Pumpable now.
    Idle(ReplicaLink),
    /// Inside its `ready()` future.
    Parked(Parked),
    /// Closed, or the open failed; never reopened here.
    Closed,
}

impl LinkSlot {
    /// Whether the channel ended or never opened.
    pub(crate) const fn is_closed(&self) -> bool {
        matches!(self, Self::Closed)
    }

    /// Feeds available frames to `target` and routes its outputs.
    ///
    /// Returns the number of replica inputs handled. Never blocks.
    pub(crate) fn pump_with<T>(
        &mut self,
        target: &mut T,
        handle: impl FnMut(&mut T, ReplicaInput),
        poll: impl FnMut(&mut T) -> Option<ReplicaOutput>,
    ) -> usize {
        // A no-op poll never loses a wakeup: `poll_ready` re-polls with the
        // real waker before the owner sleeps.
        let mut cx = Context::from_waker(Waker::noop());
        // Pump only once the link's own wakeup resolved: then it has work.
        if self.poll_ready(&mut cx).is_pending() {
            return 0;
        }
        let Self::Idle(link) = self else {
            return 0;
        };
        let inputs = link.pump_with(target, handle, poll).inputs;
        if link.is_closed() {
            *self = Self::Closed;
        }
        inputs
    }

    /// Ready when a pump can make progress.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let parked = match std::mem::replace(self, Self::Closed) {
            Self::Opening(mut opening) => match Pin::new(&mut opening).poll(cx) {
                Poll::Ready(Ok(link)) => Box::pin(park(link)),
                Poll::Ready(Err(_)) => return Poll::Pending,
                Poll::Pending => {
                    *self = Self::Opening(opening);
                    return Poll::Pending;
                }
            },
            Self::Idle(link) => Box::pin(park(link)),
            Self::Parked(parked) => parked,
            Self::Closed => return Poll::Pending,
        };
        self.resume(parked, cx)
    }

    fn resume(&mut self, mut parked: Parked, cx: &mut Context<'_>) -> Poll<()> {
        match parked.as_mut().poll(cx) {
            Poll::Ready(link) => {
                *self = Self::Idle(link);
                Poll::Ready(())
            }
            Poll::Pending => {
                *self = Self::Parked(parked);
                Poll::Pending
            }
        }
    }
}

async fn park(mut link: ReplicaLink) -> ReplicaLink {
    link.ready().await;
    link
}
