//! The owner loop: one tokio task per node, one UDP socket (D56; 12-node.md, rules 4–7).
//! The socket is `lattice-link`'s [`LinkSocket`] (15-link.md, step 4).
//!
//! The loop makes no decision. It reads the socket, the handles' commands and signals, the
//! change counter and the clock, feeds each to [`Node`] with `now` and `wall` read once,
//! carries out the outputs, and pulls datagrams while the socket is writable.

use crate::msg::{CallId, Cmd, ConnKey, Signal, Value};
use crate::node::{Input, Node, Output, Pull, Transmit};
use bytes::BytesMut;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use lattice_link::{LinkParts, LinkPort, LinkReply, LinkSocket, PortCall, Sent};
use lattice_transport::TransportError;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{mpsc, oneshot, watch};

mod parts;
#[cfg(test)]
mod tests;
mod wrap;

pub(crate) use parts::{Call, CmdTx, ConnParts, Reply, StreamParts, TransportParts};

/// Transmits pulled per loop iteration (12-node.md, rule 6; proposed).
const LOOP_BUDGET: usize = 64;

/// Ready datagrams, then ready commands, taken per loop iteration, each (rule 6; proposed).
const SHARE: usize = 32;

/// Pending commands per node (rule 16; proposed).
const CMD_CAPACITY: usize = 256;

/// Largest UDP datagram read.
const RECV_BUF: usize = 64 * 1024;

/// What the loop waits for besides the socket, the commands and the clock (rules 17, 18,
/// 20).
enum Wake {
    /// A handle's close or drop signal.
    Signal(Signal),
    /// A full read channel has room again.
    Room(wrap::ReadKey),
    /// A receive half dropped: its read channel closed.
    ReaderGone(wrap::ReadKey),
}

/// One wait of the loop.
type SignalFuture = Pin<Box<dyn Future<Output = Option<Wake>> + Send>>;

/// Starts the owner task on the link's socket and returns the transport handle's parts.
///
/// # Errors
///
/// [`TransportError::Io`] when the TLS config fails or the OS gives no randomness.
pub(crate) fn spawn(parts: LinkParts) -> Result<TransportParts, TransportError> {
    let (owner, transport) = build(parts)?;
    let addr = owner.socket.local_addr().ok();
    tokio::spawn(Box::pin(owner.run()));
    tracing::info!(?addr, "quic node started");
    Ok(transport)
}

/// The owner, not yet running, and its transport handle's parts.
fn build(parts: LinkParts) -> Result<(Owner, TransportParts), TransportError> {
    let LinkParts {
        key,
        home,
        socket,
        port,
    } = parts;
    let local_id = key.node_id();
    let node = Node::new(key, Instant::now(), None, home)?;
    port.publish(node.relay_statuses());
    let (cmd_tx, cmd_rx) = mpsc::channel(CMD_CAPACITY);
    let (net_tx, net_rx) = watch::channel(0);
    let (drop_tx, drop_rx) = oneshot::channel::<()>();
    let transport = TransportParts {
        cmd: cmd_tx.clone(),
        local_id,
        network: net_tx,
        home: port.home(),
        dropped: drop_tx,
    };
    let owner = Owner::new(node, socket, port, cmd_rx, cmd_tx, net_rx);
    owner.signals.push(Box::pin(async move {
        // Sent or dropped, the transport handle is gone (rule 20).
        let _gone = drop_rx.await;
        Some(Wake::Signal(Signal::TransportDropped))
    }));
    Ok((owner, transport))
}

/// Where the answer to a [`PortCall`] goes.
enum PortReply {
    Home(oneshot::Sender<LinkReply>),
    Link(oneshot::Sender<LinkReply>),
}

/// The loop's state: the node, the socket, the reply, signal and read tables.
struct Owner {
    node: Node,
    socket: LinkSocket,
    /// The `LinkHandle`'s requests and the relay status watches (15-link.md › Handle).
    port: LinkPort,
    cmds: mpsc::Receiver<Call>,
    /// For the handles the loop builds.
    cmd_tx: CmdTx,
    network: watch::Receiver<u64>,
    replies: BTreeMap<CallId, oneshot::Sender<Reply>>,
    port_replies: BTreeMap<CallId, PortReply>,
    next_id: u64,
    signals: FuturesUnordered<SignalFuture>,
    conns: BTreeMap<ConnKey, wrap::ConnChans>,
    /// Each live receive half's read channel (rule 17).
    reads: BTreeMap<wrap::ReadKey, mpsc::Sender<crate::msg::ReadItem>>,
    /// Inputs that outputs gave rise to (`SendFailed`): fed in order.
    backlog: VecDeque<Input>,
    /// The one datagram that met `WouldBlock` (rule 5).
    pull: Pull,
    /// The pull budget ran out with transmits left.
    more: bool,
    exit: bool,
    buf: Vec<u8>,
}

impl Owner {
    fn new(
        node: Node,
        socket: LinkSocket,
        port: LinkPort,
        cmds: mpsc::Receiver<Call>,
        cmd_tx: CmdTx,
        network: watch::Receiver<u64>,
    ) -> Self {
        Self {
            node,
            socket,
            port,
            cmds,
            cmd_tx,
            network,
            replies: BTreeMap::new(),
            port_replies: BTreeMap::new(),
            next_id: 0,
            signals: FuturesUnordered::new(),
            conns: BTreeMap::new(),
            reads: BTreeMap::new(),
            backlog: VecDeque::new(),
            pull: Pull::default(),
            more: false,
            exit: false,
            buf: vec![0; RECV_BUF],
        }
    }

    async fn run(mut self) {
        while !self.exit {
            let deadline = self.deadline();
            tokio::select! {
                got = self.socket.recv_from(&mut self.buf) => self.on_recv(got),
                Some(call) = self.cmds.recv() => self.on_call(call),
                Some(call) = self.port.recv() => self.on_port(call),
                Some(signal) = self.signals.next(), if !self.signals.is_empty() => self.on_signal(signal),
                Ok(()) = self.network.changed() => self.feed(Input::NetworkChanged),
                Ok(()) = self.socket.writable(), if self.pull.holding() => {}
                () = tokio::time::sleep_until(deadline) => self.feed(Input::Timer),
                () = std::future::ready(()), if self.more => {}
            }
            self.more_inputs();
            self.flush();
        }
        if let Some(t) = self.pull.take_held() {
            let sent = self.socket.try_send_to(&t.bytes, t.to);
            if sent != Sent::Done {
                // The node is gone: the held datagram (maybe a CONNECTION_CLOSE) gets one try.
                tracing::debug!(?sent, "last held datagram lost");
            }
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
            Output::Read { conn, stream, item } => self.push_read((conn, stream), item),
            Output::ReadFull { conn, stream } => self.read_full((conn, stream)),
            Output::Publish { conn, shown } => {
                if let Some(chans) = self.conns.get(&conn) {
                    wrap::publish_status(&chans.status, shown);
                }
            }
            Output::Forget { conn } => {
                self.conns.remove(&conn);
            }
            Output::Relays(statuses) => self.port.publish(statuses),
            Output::Exit => self.exit = true,
        }
    }

    /// Sends a reply. A gone handle drops it, and its ends signal their drops (rule 17).
    fn reply(&mut self, id: CallId, value: Value) {
        if let Some(port) = self.port_replies.remove(&id) {
            return port_reply(port, value);
        }
        let Some(tx) = self.replies.remove(&id) else {
            return;
        };
        if tx.send(self.wrap(value)).is_err() {
            tracing::debug!(?id, "reply dropped: its caller is gone");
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
                Some(Wake::Signal(Signal::Cancelled { call: id }))
            }));
        }
        self.feed(Input::Command { id, cmd: call.cmd });
    }

    /// A `LinkHandle` request: a command of the node whose answer goes to its oneshot.
    fn on_port(&mut self, call: PortCall) {
        self.next_id = self.next_id.wrapping_add(1);
        let id = CallId(self.next_id);
        let PortCall { call, reply } = call;
        let (cmd, reply) = match call {
            lattice_link::LinkCall::SetHome(relay) => {
                (Cmd::SetHome { relay }, PortReply::Home(reply))
            }
            call => (Cmd::Link(call), PortReply::Link(reply)),
        };
        self.port_replies.insert(id, reply);
        self.feed(Input::Command { id, cmd });
    }

    fn on_signal(&mut self, wake: Option<Wake>) {
        if let Some(signal) = wake.and_then(|w| self.wake_input(w)) {
            self.feed(Input::Signal(signal));
        }
    }

    /// Takes more ready inputs: at most [`SHARE`] datagrams, then at most [`SHARE`]
    /// commands (rule 6).
    fn more_inputs(&mut self) {
        for _ in 0..SHARE {
            if !self.try_datagram() {
                break;
            }
        }
        for _ in 0..SHARE {
            if !self.try_command() {
                break;
            }
        }
    }

    fn try_datagram(&mut self) -> bool {
        match self.socket.try_recv_from(&mut self.buf) {
            Some(got) => {
                self.on_recv(got);
                true
            }
            None => false,
        }
    }

    fn try_command(&mut self) -> bool {
        if let Ok(call) = self.cmds.try_recv() {
            self.on_call(call);
            return true;
        }
        match self.port.try_recv() {
            Some(call) => {
                self.on_port(call);
                true
            }
            None => false,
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
            Sent::Done => true,
            Sent::WouldBlock => {
                self.pull.hold(t);
                false
            }
            Sent::Failed(kind) => {
                // Loss for quinn-proto, never an error (rule 7).
                self.feed(Input::SendFailed { to: t.to, kind });
                true
            }
        }
    }
}

/// Answers a `LinkHandle` request. A refused command (a drain) drops the oneshot: the handle
/// sees the node gone.
fn port_reply(port: PortReply, value: Value) {
    let sent = match (port, value) {
        (PortReply::Home(done), Value::Done(Ok(()))) => done.send(LinkReply::HomeSet).is_ok(),
        (PortReply::Link(reply), Value::Link(answer)) => reply.send(answer).is_ok(),
        _ => true,
    };
    if !sent {
        tracing::debug!("link reply dropped: its caller is gone");
    }
}
