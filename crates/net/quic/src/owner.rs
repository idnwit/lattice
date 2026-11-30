//! The owner loop: one tokio task per node, one UDP socket (D56; 12-node.md, rules 4–7).
//!
//! The loop makes no decision. It reads the socket, the handles' commands and signals, the
//! change counter and the clock, feeds each to [`Node`] with `now` and `wall` read once,
//! carries out the outputs, and pulls datagrams while the socket is writable.

use crate::handle::{Call, CmdTx, NodeTransport, RelayWatches, Reply};
use crate::node::{CallId, Input, Node, Output, Pull, Signal, Transmit, Value};
use bytes::BytesMut;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use lattice_key::NodeKey;
use lattice_transport::{HomeRelay, RelayStatus, TransportError};
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};

#[cfg(test)]
mod tests;
mod wrap;

/// Inputs per loop iteration (12-node.md, rule 6; proposed).
const LOOP_BUDGET: usize = 64;

/// The share of one source while both have work (rule 6).
const SHARE: usize = LOOP_BUDGET / 2;

/// Pending commands per node (rule 16; proposed).
const CMD_CAPACITY: usize = 256;

/// Largest UDP datagram read.
const RECV_BUF: usize = 64 * 1024;

/// A handle's close or drop signal, as the loop waits for it (rules 18, 20).
type SignalFuture = Pin<Box<dyn Future<Output = Option<Signal>> + Send>>;

/// Binds the socket, starts the owner task, and returns the transport handle.
///
/// # Errors
///
/// [`TransportError::Io`] when the socket cannot bind or the TLS config fails.
pub(crate) async fn spawn(
    key: Arc<NodeKey>,
    bind: SocketAddr,
    home: Option<HomeRelay>,
) -> Result<NodeTransport, TransportError> {
    let (owner, transport) = build(key, bind, home).await?;
    tokio::spawn(Box::pin(owner.run()));
    tracing::info!(addr = %transport.local_addr(), "quic node bound");
    Ok(transport)
}

/// The owner, not yet running, and its transport handle.
async fn build(
    key: Arc<NodeKey>,
    bind: SocketAddr,
    home: Option<HomeRelay>,
) -> Result<(Owner, NodeTransport), TransportError> {
    let io = |e: std::io::Error| TransportError::Io(e.to_string());
    let socket = UdpSocket::bind(bind).await.map_err(io)?;
    let local_addr = socket.local_addr().map_err(io)?;
    let local_id = key.node_id();
    let node = Node::new(key, Instant::now(), None, home)?;
    let statuses = node.relay_statuses();
    let home_tx = match (home, statuses.first()) {
        (Some(_), Some(first)) => Some(watch::Sender::new(*first)),
        _ => None,
    };
    let (all_tx, all_rx) = watch::channel(statuses);
    let watches = RelayWatches {
        all: all_rx,
        home: home_tx.as_ref().map(watch::Sender::subscribe),
    };
    let (cmd_tx, cmd_rx) = mpsc::channel(CMD_CAPACITY);
    let (net_tx, net_rx) = watch::channel(0);
    let (drop_tx, drop_rx) = oneshot::channel::<()>();
    let mut owner = Owner::new(node, socket, cmd_rx, cmd_tx.clone(), net_rx);
    owner.relays = Some((all_tx, home_tx));
    owner.signals.push(Box::pin(async move {
        // Sent or dropped, the transport handle is gone (rule 20).
        let _gone = drop_rx.await;
        Some(Signal::TransportDropped)
    }));
    let transport = NodeTransport::new(cmd_tx, local_id, local_addr, net_tx, watches, drop_tx);
    Ok((owner, transport))
}

/// The loop's state: the node, the socket, the reply and signal tables.
struct Owner {
    node: Node,
    socket: UdpSocket,
    cmds: mpsc::Receiver<Call>,
    /// For the handles the loop builds.
    cmd_tx: CmdTx,
    network: watch::Receiver<u64>,
    replies: BTreeMap<CallId, oneshot::Sender<Reply>>,
    next_id: u64,
    signals: FuturesUnordered<SignalFuture>,
    conns: BTreeMap<crate::node::ConnKey, wrap::ConnChans>,
    /// Inputs that outputs gave rise to (`Unclaimed`, `SendFailed`): fed in order.
    backlog: VecDeque<Input>,
    /// The one datagram that met `WouldBlock` (rule 5).
    pull: Pull,
    /// The pull budget ran out with transmits left.
    more: bool,
    exit: bool,
    buf: Vec<u8>,
    /// The statuses for the handles: every registration's, and the home one's (rule 19).
    relays: Option<RelayTx>,
}

/// The owner's ends of the relay status watches.
type RelayTx = (
    watch::Sender<Vec<RelayStatus>>,
    Option<watch::Sender<RelayStatus>>,
);

impl Owner {
    fn new(
        node: Node,
        socket: UdpSocket,
        cmds: mpsc::Receiver<Call>,
        cmd_tx: CmdTx,
        network: watch::Receiver<u64>,
    ) -> Self {
        Self {
            node,
            socket,
            cmds,
            cmd_tx,
            network,
            replies: BTreeMap::new(),
            next_id: 0,
            signals: FuturesUnordered::new(),
            conns: BTreeMap::new(),
            backlog: VecDeque::new(),
            pull: Pull::default(),
            more: false,
            exit: false,
            buf: vec![0; RECV_BUF],
            relays: None,
        }
    }

    async fn run(mut self) {
        while !self.exit {
            let deadline = self.deadline();
            tokio::select! {
                got = self.socket.recv_from(&mut self.buf) => self.on_recv(got),
                Some(call) = self.cmds.recv() => self.on_call(call),
                Some(signal) = self.signals.next(), if !self.signals.is_empty() => self.on_signal(signal),
                Ok(()) = self.network.changed() => self.feed(Input::NetworkChanged),
                Ok(()) = self.socket.writable(), if self.pull.holding() => {}
                () = tokio::time::sleep_until(deadline) => self.feed(Input::Timer),
                () = std::future::ready(()), if self.more => {}
            }
            self.more_inputs();
            self.flush();
        }
        if let Some(t) = self.pull.take_held()
            && let Err(e) = self.socket.try_send_to(&t.bytes, t.to)
        {
            // The node is gone: the held datagram (maybe a CONNECTION_CLOSE) gets one try.
            tracing::debug!(%e, "last held datagram lost");
        }
        tracing::debug!("quic node exits");
    }

    /// The node's deadline, or far away.
    fn deadline(&mut self) -> tokio::time::Instant {
        let far = Duration::from_secs(3600);
        let at = self
            .node
            .deadline()
            .unwrap_or_else(|| self.now().saturating_add(far));
        tokio::time::Instant::from_std(
            self.node
                .epoch()
                .checked_add(at)
                .unwrap_or_else(Instant::now),
        )
    }

    fn now(&self) -> Duration {
        Instant::now().saturating_duration_since(self.node.epoch())
    }

    /// Feeds `input` and carries out every output, then the backlog it caused.
    fn feed(&mut self, input: Input) {
        self.backlog.push_back(input);
        while let Some(input) = self.backlog.pop_front() {
            if self.exit {
                return;
            }
            let outputs = self.node.handle(self.now(), SystemTime::now(), input);
            for out in outputs {
                self.output(out);
            }
        }
    }

    fn output(&mut self, out: Output) {
        match out {
            Output::Reply { id, value } => self.reply(id, value),
            Output::Publish { conn, shown } => {
                if let Some(chans) = self.conns.get(&conn) {
                    wrap::publish_status(&chans.status, shown);
                }
            }
            Output::Forget { conn } => {
                self.conns.remove(&conn);
            }
            Output::Relays(statuses) => self.publish_relays(statuses),
            Output::Exit => self.exit = true,
        }
    }

    /// Writes the status watches; the home relay's only when it changed (rule 19).
    fn publish_relays(&mut self, statuses: Vec<RelayStatus>) {
        let Some((all, home)) = &self.relays else {
            return;
        };
        if let (Some(home), Some(first)) = (home, statuses.first()) {
            home.send_if_modified(|now| {
                let changed = now != first;
                *now = *first;
                changed
            });
        }
        all.send_replace(statuses);
    }

    /// Sends a reply; a gone handle makes it `Unclaimed` (rule 17).
    fn reply(&mut self, id: CallId, value: Value) {
        let Some(tx) = self.replies.remove(&id) else {
            return;
        };
        let kept = value.clone();
        let reply = self.wrap(value);
        if let Err(back) = tx.send(reply) {
            wrap::disarm(back);
            self.backlog.push_back(Input::Unclaimed { id, value: kept });
        }
    }

    fn on_recv(&mut self, got: std::io::Result<(usize, SocketAddr)>) {
        match got {
            Ok((n, from)) => {
                let bytes = BytesMut::from(self.buf.get(..n).unwrap_or_default());
                self.feed(Input::Datagram { from, bytes });
            }
            // An ICMP error from an earlier send, or a transient fault: nothing to feed.
            Err(e) => tracing::debug!(%e, "udp receive failed"),
        }
    }

    fn on_call(&mut self, call: Call) {
        self.next_id = self.next_id.wrapping_add(1);
        let id = CallId(self.next_id);
        if let Some(tx) = call.reply {
            self.replies.insert(id, tx);
        }
        if let Some(cancel) = call.cancel {
            self.signals.push(Box::pin(async move {
                // Sent or dropped, the caller is done: a finished command ignores it.
                let _done = cancel.await;
                Some(Signal::Cancelled { call: id })
            }));
        }
        self.feed(Input::Command { id, cmd: call.cmd });
    }

    fn on_signal(&mut self, signal: Option<Signal>) {
        if let Some(signal) = signal {
            self.feed(Input::Signal(signal));
        }
    }

    /// Takes more ready inputs, up to [`LOOP_BUDGET`] in all and [`SHARE`] per source
    /// while both have work (rule 6).
    fn more_inputs(&mut self) {
        let (mut datagrams, mut commands) = (0, 0);
        let (mut no_datagram, mut no_command) = (false, false);
        while datagrams + commands + 1 < LOOP_BUDGET && !(no_datagram && no_command) {
            if !no_datagram && (datagrams < SHARE || no_command) {
                no_datagram = !self.try_datagram();
                datagrams += usize::from(!no_datagram);
            }
            if !no_command && (commands < SHARE || no_datagram) {
                no_command = !self.try_command();
                commands += usize::from(!no_command);
            }
            if datagrams >= SHARE && commands >= SHARE {
                return;
            }
        }
    }

    fn try_datagram(&mut self) -> bool {
        match self.socket.try_recv_from(&mut self.buf) {
            Ok(got) => {
                self.on_recv(Ok(got));
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(e) => {
                self.on_recv(Err(e));
                true
            }
        }
    }

    fn try_command(&mut self) -> bool {
        match self.cmds.try_recv() {
            Ok(call) => {
                self.on_call(call);
                true
            }
            Err(_) => false,
        }
    }

    /// Pulls and sends datagrams while the socket is writable, at most [`LOOP_BUDGET`]
    /// (rules 5, 6). `WouldBlock` parks one datagram and pulls no more until it went out.
    fn flush(&mut self) {
        self.more = false;
        for _ in 0..LOOP_BUDGET {
            if self.exit {
                return;
            }
            let now = self.now();
            let Some(t) = self.pull.next(&mut self.node, now) else {
                return;
            };
            if !self.send(t) {
                return;
            }
        }
        self.more = true;
    }

    /// `false` when the socket would block: `t` is held.
    fn send(&mut self, t: Transmit) -> bool {
        match self.socket.try_send_to(&t.bytes, t.to) {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                self.pull.hold(t);
                false
            }
            Err(e) => {
                // Loss for quinn-proto, never an error (rule 7).
                self.feed(Input::SendFailed {
                    to: t.to,
                    kind: e.kind(),
                });
                true
            }
        }
    }
}
