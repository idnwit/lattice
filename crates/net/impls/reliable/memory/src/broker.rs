//! Accept broker: the single owner of one end's inbound stream queue.
//!
//! `ReliableConn::accept_bi` takes `&self`, but receiving from a queue needs
//! `&mut`. Without locks the receiver needs one owner, so each connection end
//! runs one plain OS thread that pairs accept requests with inbound streams.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

use tokio::sync::{mpsc, oneshot};

use crate::stream::StreamPair;

/// One pending `accept_bi` call waiting for the next inbound stream.
pub(crate) type AcceptRequest = oneshot::Sender<StreamPair>;

/// Spawns the broker thread of one connection end.
///
/// The thread exits when the end's own handles are all dropped (`requests`
/// closes) or the peer's handles are all dropped (`incoming` closes).
pub(crate) fn spawn(
    requests: mpsc::Receiver<AcceptRequest>,
    incoming: mpsc::Receiver<StreamPair>,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name("lattice-reliable-memory-accept".to_owned())
        .spawn(move || block_on(run(requests, incoming)))
        .map(drop)
}

async fn run(
    mut requests: mpsc::Receiver<AcceptRequest>,
    mut incoming: mpsc::Receiver<StreamPair>,
) {
    let mut waiting: Option<AcceptRequest> = None;
    let mut pending: Option<StreamPair> = None;
    loop {
        tokio::select! {
            request = requests.recv(), if waiting.is_none() => match request {
                Some(request) => waiting = Some(request),
                None => return,
            },
            () = cancelled(&mut waiting), if waiting.is_some() => waiting = None,
            pair = incoming.recv(), if pending.is_none() => match pair {
                Some(pair) => pending = Some(pair),
                None => return,
            },
        }
        if waiting.is_none() || pending.is_none() {
            continue;
        }
        if let (Some(request), Some(pair)) = (waiting.take(), pending.take()) {
            // A cancelled accept returns the stream for the next request.
            if let Err(pair) = request.send(pair) {
                pending = Some(pair);
            }
        }
    }
}

async fn cancelled(waiting: &mut Option<AcceptRequest>) {
    match waiting {
        Some(request) => request.closed().await,
        None => std::future::pending().await,
    }
}

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}
