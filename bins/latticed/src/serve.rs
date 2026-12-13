//! Inbound serving (LD-7 to LD-13): one owner loop drives the worker
//! runtime; each connection's calls and sync channels are served on their
//! own tasks.

use crate::error::DaemonError;
use crate::signals::StopSignals;
use crate::start::Runtime;
use lattice_link_contract::NodeId;
use lattice_node::{Incoming, NodeConn, NodeConnIncoming, NodeHandle, NodeIncoming};
use lattice_reliable_quic::{QuicConn, QuicRecvStream, QuicSendStream};
use lattice_rpc::{Channel, MethodRouter, RpcConn};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;
use tokio::sync::mpsc;
use tokio::task::LocalSet;

/// Capacity of the sync channel queue from connection tasks to the owner.
///
/// Worker-local backpressure bound: a full queue makes a connection task
/// await space before it accepts its next stream.
const CHANNEL_QUEUE_LEN: usize = 16;

type SyncChannel = Channel<QuicSendStream, QuicRecvStream>;

/// Serves on `executor` until a stop signal (`Ok`) or the end of the
/// inbound connection stream (`Err`).
pub(crate) fn serve(
    executor: &tokio::runtime::Runtime,
    node: &mut NodeHandle,
    runtime: Runtime,
    mut stop: StopSignals,
) -> Result<(), DaemonError> {
    let incoming = node
        .incoming()
        .map_err(|error| DaemonError::io(format!("incoming: {error}")))?;
    let local = LocalSet::new();
    let mut owner = Owner::new(runtime, incoming);
    let served = local.run_until(async move { owner.run(&mut stop).await });
    executor.block_on(served)
}

/// The single owner of the worker runtime (architecture: no locks).
struct Owner {
    runtime: Runtime,
    incoming: Incoming,
    /// The latest connection of each deck, for the worker's `pkg.get`.
    decks: BTreeMap<NodeId, RpcConn<QuicConn>>,
    channels: mpsc::Receiver<SyncChannel>,
    channel_sender: mpsc::Sender<SyncChannel>,
}

/// One owner wakeup.
enum Event {
    Stop,
    Connection(Option<(NodeId, NodeConn)>),
    Channel(Option<SyncChannel>),
    Ready,
}

impl Owner {
    fn new(runtime: Runtime, incoming: Incoming) -> Self {
        let (channel_sender, channels) = mpsc::channel(CHANNEL_QUEUE_LEN);
        Self {
            runtime,
            incoming,
            decks: BTreeMap::new(),
            channels,
            channel_sender,
        }
    }

    /// Blocks until a signal, a connection, a channel, or runtime work is
    /// due; it never polls on a tick (LD-13).
    async fn run(&mut self, stop: &mut StopSignals) -> Result<(), DaemonError> {
        loop {
            let event = tokio::select! {
                () = stop.recv() => Event::Stop,
                next = self.incoming.next() => Event::Connection(next),
                next = self.channels.recv() => Event::Channel(next),
                () = self.runtime.ready() => Event::Ready,
            };
            match event {
                Event::Stop => return Ok(()),
                Event::Connection(Some((peer, conn))) => self.on_connection(peer, conn),
                Event::Connection(None) => {
                    return Err(DaemonError::io("the inbound connection stream ended"));
                }
                Event::Channel(Some(channel)) => self.on_channel(channel),
                // The owner holds a sender, so the queue never closes.
                Event::Channel(None) => {}
                Event::Ready => self.on_ready(),
            }
        }
    }

    /// A pinned deck connected (LD-7): its own router serves its calls.
    fn on_connection(&mut self, peer: NodeId, mut conn: NodeConn) {
        let streams = match conn.incoming() {
            Ok(streams) => streams,
            Err(error) => {
                tracing::warn!(%peer, %error, "connection streams unavailable");
                return;
            }
        };
        let mut router = MethodRouter::new();
        self.runtime.register(&mut router, peer);
        self.decks.insert(peer, conn.rpc());
        tracing::info!(%peer, "deck connected");
        let channels = self.channel_sender.clone();
        tokio::task::spawn_local(serve_connection(peer, streams, Rc::new(router), channels));
    }

    /// One sync channel: the runtime refuses any other channel id.
    fn on_channel(&mut self, channel: SyncChannel) {
        match self.runtime.accept_sync(channel) {
            Ok(driver) => {
                tokio::task::spawn_local(async move {
                    if let Err(error) = driver.serve().await {
                        tracing::debug!(code = error.code(), "sync channel ended");
                    }
                });
            }
            Err(error) => tracing::debug!(code = error.code(), "channel refused"),
        }
    }

    /// Runtime work: provisioning, reconciliation, calls, and sync. One
    /// failure is logged and never stops the daemon (LD-9).
    fn on_ready(&mut self) {
        let pump = match self.runtime.pump(Instant::now()) {
            Ok(pump) => pump,
            Err(error) => {
                tracing::warn!(code = error.code(), "runtime pump failed");
                return;
            }
        };
        let Some(fetch) = pump.packages.fetch else {
            return;
        };
        match self.decks.get(&fetch.source()) {
            Some(conn) => {
                let task = self
                    .runtime
                    .fetch_task(RpcConn::new(conn.conn().clone()), fetch);
                tokio::task::spawn_local(task);
            }
            None => tracing::warn!(peer = %fetch.source(), "package source not connected"),
        }
    }
}

/// Serves one connection: each call on its own task (LD-8), each channel
/// handed to the owner. Unknown methods reset (LD-10).
async fn serve_connection(
    peer: NodeId,
    mut streams: NodeConnIncoming,
    router: Rc<MethodRouter<QuicSendStream>>,
    channels: mpsc::Sender<SyncChannel>,
) {
    while let Some(item) = streams.next().await {
        match item {
            NodeIncoming::Call(call) => {
                let router = Rc::clone(&router);
                tokio::task::spawn_local(async move {
                    if let Err(error) = router.dispatch(call).await {
                        tracing::debug!(%error, "call reset");
                    }
                });
            }
            NodeIncoming::Channel(channel) => {
                if channels.send(channel).await.is_err() {
                    return;
                }
            }
        }
    }
    tracing::info!(%peer, "deck connection ended");
}
