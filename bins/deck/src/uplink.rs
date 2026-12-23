//! The deck's worker uplink: one dial per closed connection, each open
//! connection bound and served, and the core status of the worker peer
//! (RC-1, RC-19 to RC-21 of `docs/specs/ui/06-reconnect.md`).

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use gpui::{App, AsyncApp, Entity, Task};
use lattice_link_contract::NodeId;
use lattice_node::StatusMap;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use tokio::sync::watch;

use crate::host::DeckHost;
use crate::link::Connection;

/// One dial of the worker peer.
pub(crate) type DialFuture<C> = Pin<Box<dyn Future<Output = Result<RpcConn<C>, DialFailure>>>>;

/// Why a dial gave no connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialFailure {
    /// The transport re-dials (RL-15); the next dial waits for it (RL-27).
    Redialed(&'static str),
    /// Nothing re-dials: `Auth`, shutdown, or a local failure (RL-26).
    Final(&'static str),
}

/// Where the deck's worker connections and core status come from.
pub(crate) struct Uplink<C> {
    /// The worker peer.
    pub(crate) peer: NodeId,
    /// One dial per call; the deck calls it again only after a connection
    /// closed or a dial failed, never on a timer (RC-1, RC-19).
    pub(crate) dial: Box<dyn FnMut() -> DialFuture<C>>,
    /// Core status snapshots of the pinned peers (CX-48, CX-68).
    pub(crate) status: watch::Receiver<StatusMap>,
}

/// Starts the connection and status followers of `host`; dropping the tasks
/// stops them.
pub(crate) fn follow<C>(
    host: &Entity<DeckHost<C>>,
    uplink: Uplink<C>,
    cx: &mut App,
) -> [Task<()>; 2]
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let Uplink { peer, dial, status } = uplink;
    let connected = host.clone();
    let connection = cx.spawn(async move |cx| follow_connection(connected, peer, dial, cx).await);
    let watched = host.clone();
    let status = cx.spawn(async move |cx| follow_status(watched, peer, status, cx).await);
    [connection, status]
}

/// Dials, binds, and serves each worker connection until it closes, then
/// dials again; the transport owns the re-dial cadence (RC-1, RC-19).
async fn follow_connection<C>(
    host: Entity<DeckHost<C>>,
    peer: NodeId,
    mut dial: Box<dyn FnMut() -> DialFuture<C>>,
    cx: &mut AsyncApp,
) where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let methods = host.read_with(cx, |host, _| Rc::clone(&host.methods));
    loop {
        let code = match dial().await {
            Ok(rpc) => {
                let accepting = RpcConn::new(rpc.conn().clone());
                host.update(cx, |host, cx| host.bind(peer, rpc, cx));
                let code = serve(&accepting, &methods, cx).await;
                tracing::info!(peer = %peer, code, "worker connection closed");
                code
            }
            Err(DialFailure::Redialed(code)) => {
                tracing::warn!(peer = %peer, code, "worker dial failed");
                code
            }
            Err(DialFailure::Final(code)) => {
                tracing::error!(peer = %peer, code, "worker connection failed");
                host.update(cx, |host, cx| {
                    host.set_connection(peer, Connection::Closed { code }, cx);
                });
                return;
            }
        };
        host.update(cx, |host, cx| {
            host.set_connection(peer, Connection::Closed { code }, cx);
        });
    }
}

/// Accepts the worker's calls until the connection ends; returns its code.
async fn serve<C>(
    rpc: &RpcConn<C>,
    methods: &Rc<MethodRouter<C::Send>>,
    cx: &mut AsyncApp,
) -> &'static str
where
    C: ReliableConn + Sync + 'static,
    C::Send: 'static,
{
    loop {
        match rpc.accept().await {
            Ok(Incoming::Call(call)) => {
                let methods = Rc::clone(methods);
                cx.spawn(async move |_| {
                    // A failed dispatch resets that call only.
                    drop(methods.dispatch(call).await);
                })
                .detach();
            }
            // The deck serves no sync channel; dropping it ends it.
            Ok(Incoming::Channel(channel)) => drop(channel),
            Err(error) => return error.code(),
        }
    }
}

/// Shows every core status snapshot of `peer` until the source ends.
async fn follow_status<C>(
    host: Entity<DeckHost<C>>,
    peer: NodeId,
    mut status: watch::Receiver<StatusMap>,
    cx: &mut AsyncApp,
) where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    loop {
        let current = status.borrow_and_update().get(&peer).copied();
        host.update(cx, |host, cx| host.set_status(peer, current, cx));
        if status.changed().await.is_err() {
            return;
        }
    }
}
