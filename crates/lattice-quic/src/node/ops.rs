//! Commands, handle signals and unclaimed replies (12-node.md, rules 16–20).

use super::{CallId, Cmd, ConnKey, Node, Origin, Output, Signal, Value};
use crate::tls;
use lattice_key::NodeId;
use lattice_transport::{CloseReason, TransportError};
use std::net::SocketAddr;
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
            Cmd::AddPeer { peer, addr } => {
                self.peers.insert(peer, addr);
                self.reply(id, Value::Done(Ok(())));
            }
            Cmd::Connect { peer } => self.connect(at, id, peer),
            Cmd::DialAt { peer, addr } => {
                self.dial(at, id, peer, addr, false);
            }
            Cmd::Accept => self.acceptors.push_back(id),
            Cmd::Shutdown => self.start_drain(at, Some(id)),
            cmd @ (Cmd::DialRelay { .. }
            | Cmd::Probe { .. }
            | Cmd::SetHome { .. }
            | Cmd::AddPeerRelay { .. }
            | Cmd::PinOf { .. }
            | Cmd::SetPin { .. }) => self.relay_command(at, id, cmd),
            cmd => self.conn_command(id, cmd),
        }
    }

    /// A command after a drain started fails with `transport.closed`.
    fn refuse(&mut self, id: CallId, cmd: &Cmd) {
        let closed = TransportError::Closed;
        let value = match cmd {
            Cmd::Connect { .. } | Cmd::DialAt { .. } | Cmd::DialRelay { .. } | Cmd::Accept => {
                Value::Conn(Err(closed))
            }
            Cmd::Probe { .. } => Value::Probe(None),
            Cmd::PinOf { .. } => Value::Pin(None),
            Cmd::OpenBi { .. } | Cmd::AcceptBi { .. } => Value::Stream(Err(closed)),
            Cmd::Read { .. } => Value::Read(Err(closed)),
            Cmd::RecvDatagram { .. } => Value::Datagram(Err(closed)),
            Cmd::AddPeer { .. }
            | Cmd::Write { .. }
            | Cmd::SendDatagram { .. }
            | Cmd::Shutdown
            | Cmd::SetHome { .. }
            | Cmd::AddPeerRelay { .. }
            | Cmd::SetPin { .. } => Value::Done(Err(closed)),
        };
        self.reply(id, value);
    }

    /// A command on one connection; an unknown one fails with `transport.closed`.
    fn conn_command(&mut self, id: CallId, cmd: Cmd) {
        let key = match &cmd {
            Cmd::OpenBi { conn }
            | Cmd::AcceptBi { conn }
            | Cmd::Write { conn, .. }
            | Cmd::Read { conn, .. }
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
            Cmd::Read { stream, max, .. } => c.read(id, stream, max, out),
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

    /// `connect`: the open connection to `peer` (D4), a dial in progress, or a new dial at
    /// its address.
    fn connect(&mut self, at: Instant, id: CallId, peer: NodeId) {
        let open = self.reuse.get(&peer).copied();
        if let Some(c) = open
            .and_then(|k| self.conns.get_mut(&k))
            .filter(|c| c.lost.is_none())
        {
            if !c.established {
                c.dialers.push(id);
                return;
            }
            c.handles = c.handles.saturating_add(1);
            let conn = super::NewConn {
                key: c.key,
                peer,
                origin: Origin::Reused,
                link: c.link(),
                datagram_max: c.datagram_max(),
            };
            return self.reply(id, Value::Conn(Ok(conn)));
        }
        if let Some(addr) = self.peers.get(&peer).copied() {
            self.dial(at, id, peer, addr, true);
            return;
        }
        let via = self.peer_relays.get(&peer).copied();
        self.wait_relay(at, id, peer, via, super::relay::REGISTER_WAIT, true);
    }

    /// Starts a handshake with `peer` at `addr`. TLS pins `peer`.
    pub(super) fn dial(
        &mut self,
        at: Instant,
        id: CallId,
        peer: NodeId,
        addr: SocketAddr,
        reuse: bool,
    ) -> Option<ConnKey> {
        let started = self.identity.client_config(peer).and_then(|cfg| {
            self.endpoint
                .connect(at, cfg, addr, tls::SERVER_NAME)
                .map_err(|e| TransportError::Io(e.to_string()))
        });
        let (ch, conn) = match started {
            Ok(started) => started,
            Err(e) => {
                self.reply(id, Value::Conn(Err(e)));
                return None;
            }
        };
        let key = self.insert(ch, conn);
        if let Some(c) = self.conns.get_mut(&key) {
            c.dialed = true;
            c.peer = Some(peer);
            c.dialers.push(id);
        }
        if reuse {
            self.reuse.insert(peer, key);
        }
        tracing::debug!(?peer, %addr, "quic dial");
        Some(key)
    }

    pub(super) fn signal(&mut self, at: Instant, signal: Signal) {
        match signal {
            Signal::TransportDropped => {
                self.transport_alive = false;
                return;
            }
            Signal::Cancelled { call } => return self.cancelled(call),
            _ => {}
        }
        let key = match signal {
            Signal::Close { conn, .. }
            | Signal::ConnDropped { conn, .. }
            | Signal::SendEnded { conn, .. }
            | Signal::RecvDropped { conn, .. } => conn,
            Signal::TransportDropped | Signal::Cancelled { .. } => return,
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
            Signal::SendEnded { stream, .. } => c.send_ended(stream, out),
            Signal::RecvDropped { stream, .. } => c.recv_dropped(stream, out),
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

    /// A reply found its handle gone (rule 17): act by kind.
    pub(super) fn unclaimed(&mut self, at: Instant, id: CallId, value: Value) {
        tracing::debug!(?id, "reply unclaimed");
        match value {
            Value::Conn(Ok(nc)) => self.unclaimed_conn(at, nc.key, nc.origin),
            Value::Stream(Ok(ns)) => {
                if let Some(c) = self.conns.get_mut(&ns.conn) {
                    c.unclaimed_stream(ns, &mut self.out);
                }
            }
            // Read bytes go with their stream; the rest has nothing to undo.
            _ => {}
        }
    }

    fn unclaimed_conn(&mut self, at: Instant, key: ConnKey, origin: Origin) {
        let Some(c) = self.conns.get_mut(&key) else {
            return;
        };
        c.release_handle();
        match origin {
            // A fresh dial nobody holds: close it. Reused and joined ones stay (D4).
            Origin::Fresh if c.handles == 0 => {
                c.close(at, CloseReason::Done, &mut self.out);
                self.unreuse(key);
            }
            Origin::Accepted => {
                self.accepted.push_front(key);
            }
            Origin::Fresh | Origin::Joined | Origin::Reused => self.close_unheld(at, key),
        }
    }
}
