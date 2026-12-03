//! Commands and handle signals (12-node.md, rules 16–20).

use super::{CallId, Cmd, ConnKey, Node, Output, Signal, Value};
use crate::tls;
use lattice_key::NodeId;
use lattice_link::{LinkCall, PeerAddr};
use lattice_transport::{CloseReason, TransportError};
use std::time::Instant;

impl Node {
    fn reply(&mut self, id: CallId, value: Value) {
        self.out.push(Output::Reply { id, value });
    }

    pub(super) fn command(&mut self, at: Instant, id: CallId, cmd: Cmd) {
        if self.drain.is_some() && !matches!(cmd, Cmd::Shutdown) {
            return self.refuse(id, &cmd);
        }
        match cmd {
            Cmd::Connect { peer } => self.connect(at, id, peer),
            Cmd::Accept => self.acceptors.push_back(id),
            Cmd::Shutdown => self.start_drain(at, Some(id)),
            Cmd::Link(call) => self.link_command(at, id, call),
            cmd => self.conn_command(id, cmd),
        }
    }

    /// A `LinkHandle` request: the `LinkCore` answers it, unread here (15-link.md › Link
    /// API).
    fn link_command(&mut self, at: Instant, id: CallId, call: LinkCall) {
        let now = at.saturating_duration_since(self.epoch);
        let ticket = Self::ticket(id);
        self.link_calls.insert(ticket, id);
        self.link.command(now, ticket, call);
    }

    /// A command after a drain started fails with `transport.closed`.
    fn refuse(&mut self, id: CallId, cmd: &Cmd) {
        let closed = TransportError::Closed;
        let value = match cmd {
            Cmd::Connect { .. } | Cmd::Accept => Value::Conn(Err(closed)),
            Cmd::OpenBi { .. } | Cmd::AcceptBi { .. } => Value::Stream(Err(closed)),
            Cmd::RecvDatagram { .. } => Value::Datagram(Err(closed)),
            Cmd::Write { .. } | Cmd::SendDatagram { .. } | Cmd::Shutdown | Cmd::Link(_) => {
                Value::Done(Err(closed))
            }
        };
        self.reply(id, value);
    }

    /// A command on one connection; an unknown one fails with `transport.closed`.
    fn conn_command(&mut self, id: CallId, cmd: Cmd) {
        let key = match &cmd {
            Cmd::OpenBi { conn }
            | Cmd::AcceptBi { conn }
            | Cmd::Write { conn, .. }
            | Cmd::SendDatagram { conn, .. }
            | Cmd::RecvDatagram { conn } => *conn,
            _ => return,
        };
        let Some(c) = self.conns.get_mut(&key) else {
            return self.refuse(id, &cmd);
        };
        let out = &mut self.out;
        match cmd {
            Cmd::OpenBi { .. } => c.open_bi(id, out),
            Cmd::AcceptBi { .. } => c.accept_bi(id, out),
            Cmd::Write { stream, bytes, .. } => c.write(id, stream, bytes, out),
            Cmd::SendDatagram { bytes, .. } => {
                c.send_datagram(bytes);
                out.push(Output::Reply {
                    id,
                    value: Value::Done(Ok(())),
                });
            }
            Cmd::RecvDatagram { .. } => c.recv_datagram(id, out),
            _ => {}
        }
    }

    /// `connect`: the open connection to `peer` (D4), a dial in progress, or a new dial on
    /// its link session; none fails with `transport.unreachable` (15-link.md, rule 19).
    fn connect(&mut self, at: Instant, id: CallId, peer: NodeId) {
        if self.join(id, peer) {
            return;
        }
        let now = at.saturating_duration_since(self.epoch);
        let ticket = Self::ticket(id);
        self.sessions.insert(ticket, (id, peer));
        self.link.session(now, ticket, peer);
    }

    /// The open connection to `peer` takes `id`: at once, or when its handshake ends.
    fn join(&mut self, id: CallId, peer: NodeId) -> bool {
        let open = self.reuse.get(&peer).copied();
        let Some(c) = open
            .and_then(|k| self.conns.get_mut(&k))
            .filter(|c| c.lost.is_none())
        else {
            return false;
        };
        if !c.established {
            c.dialers.push(id);
            return true;
        }
        c.handles = c.handles.saturating_add(1);
        let conn = super::NewConn {
            key: c.key,
            peer,
            link: c.link(),
            datagram_max: c.datagram_max(),
        };
        self.reply(id, Value::Conn(Ok(conn)));
        true
    }

    /// The link session to `node` holds at `peer`: joins a connection another `connect`
    /// opened meanwhile, else dials (rule 19).
    pub(super) fn open(&mut self, at: Instant, id: CallId, node: NodeId, peer: PeerAddr) {
        if !self.join(id, node) {
            self.dial(at, id, node, peer);
        }
    }

    /// Starts a handshake with `node` at its `PeerAddr`. TLS pins `node`.
    pub(super) fn dial(&mut self, at: Instant, id: CallId, node: NodeId, peer: PeerAddr) {
        let started = self.identity.client_config(node).and_then(|cfg| {
            self.endpoint
                .connect(at, cfg, peer.addr(), tls::SERVER_NAME)
                .map_err(|e| TransportError::Io(e.to_string()))
        });
        let (ch, conn) = match started {
            Ok(started) => started,
            Err(e) => return self.reply(id, Value::Conn(Err(e))),
        };
        let key = self.insert(at, ch, conn);
        if let Some(c) = self.conns.get_mut(&key) {
            c.dialed = true;
            c.peer = Some(node);
            c.dialers.push(id);
        }
        self.reuse.insert(node, key);
        tracing::debug!(?node, ?peer, "quic dial");
    }

    pub(super) fn signal(&mut self, at: Instant, signal: Signal) {
        let key = match signal {
            Signal::Close { conn, .. }
            | Signal::ConnDropped { conn, .. }
            | Signal::SendEnded { conn, .. }
            | Signal::RecvDropped { conn, .. }
            | Signal::ReadRoom { conn, .. } => conn,
            Signal::TransportDropped => {
                self.transport_alive = false;
                return;
            }
        };
        let Some(c) = self.conns.get_mut(&key) else {
            return;
        };
        let out = &mut self.out;
        match signal {
            Signal::Close { reason, .. }
            | Signal::ConnDropped {
                close: Some(reason),
                ..
            } => {
                c.close(at, reason, out);
            }
            _ => {}
        }
        match signal {
            Signal::ConnDropped { .. } => c.release_handle(),
            Signal::SendEnded { stream, end, .. } => c.send_ended(stream, end, out),
            Signal::RecvDropped { stream, .. } => c.recv_dropped(stream),
            Signal::ReadRoom { stream, room, .. } => c.read_room(stream, room, out),
            _ => {}
        }
        if matches!(
            signal,
            Signal::Close { .. } | Signal::ConnDropped { close: Some(_), .. }
        ) {
            self.unreuse(key);
        }
        if matches!(signal, Signal::ConnDropped { .. }) {
            self.close_unheld(at, key);
        }
    }

    /// A connection with no handle stays open only while the reuse table points to it
    /// (12-node.md, rule 18; D4).
    fn close_unheld(&mut self, at: Instant, key: ConnKey) {
        if self.reuse.values().any(|k| *k == key) {
            return;
        }
        if let Some(c) = self.conns.get_mut(&key).filter(|c| c.handles == 0) {
            tracing::debug!(?key, "no handle and not reused: closed");
            c.close(at, CloseReason::Done, &mut self.out);
        }
    }
}
