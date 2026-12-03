//! quinn-proto events after each input: endpoint events, handshakes, losses, drains
//! (12-node.md, rules 20 and 22).

use super::{CallId, ConnKey, Drain, NewConn, Node, Output, SHUTDOWN_WAIT, Value};
use crate::tls;
use lattice_transport::{CloseReason, TransportError};
use quinn_proto::rustls::pki_types::CertificateDer;
use quinn_proto::{ConnectionError, Event, StreamEvent, TransportErrorCode};
use std::time::Instant;

/// TLS alert `access_denied`: our verifier refused the dialed peer's key (rustls maps
/// `ApplicationVerificationFailure` to it).
const ALERT_ACCESS_DENIED: u8 = 0x31;

impl Node {
    /// Forwards a connection's endpoint events. Forgets quinn-proto's handle once drained.
    pub(super) fn endpoint_events(&mut self, key: ConnKey) {
        let Some(c) = self.conns.get_mut(&key) else {
            return;
        };
        let Some((ch, conn)) = &mut c.quinn else {
            return;
        };
        let mut drained = false;
        while let Some(ev) = conn.poll_endpoint_events() {
            drained |= ev.is_drained();
            if let Some(back) = self.endpoint.handle_event(*ch, ev) {
                conn.handle_event(back);
            }
        }
        if drained {
            self.by_handle.remove(&ch.0);
            c.quinn = None;
        }
    }

    /// Runs every connection's events and answers what is answerable now.
    pub(super) fn pump(&mut self, at: Instant) {
        let keys: Vec<ConnKey> = self.conns.keys().copied().collect();
        for key in keys {
            self.pump_one(key, at);
        }
        self.serve_acceptors();
    }

    fn pump_one(&mut self, key: ConnKey, at: Instant) {
        let mut events = Vec::new();
        if let Some((_, conn)) = self.conns.get_mut(&key).and_then(|c| c.quinn.as_mut()) {
            while let Some(ev) = conn.poll() {
                events.push(ev);
            }
        }
        self.endpoint_events(key);
        for ev in events {
            self.event(key, at, ev);
        }
        let Some(c) = self.conns.get_mut(&key) else {
            return;
        };
        c.serve(&mut self.out);
        let ended = c.lost.is_some() || c.quinn.is_none();
        let gone = c.quinn.is_none() && c.unheld();
        // The link holds the peer while the connection lives (16-link-handshake.md, rule 33).
        if ended
            && std::mem::take(&mut c.linked)
            && let Some(peer) = c.peer_addr
        {
            self.link
                .release(at.saturating_duration_since(self.epoch), peer);
        }
        if gone {
            self.conns.remove(&key);
            self.out.push(Output::Forget { conn: key });
        }
    }

    /// One quinn-proto event of the connection `key`.
    fn event(&mut self, key: ConnKey, at: Instant, ev: Event) {
        match ev {
            Event::Connected => self.connected(key, at),
            Event::ConnectionLost { reason } => self.lost(key, reason),
            Event::Stream(StreamEvent::Readable { id }) => {
                if let Some(c) = self.conns.get_mut(&key) {
                    c.mark_readable(id);
                }
            }
            _ => {}
        }
    }

    /// A handshake ended: the link holds the peer, the connection takes its status, and
    /// dialers get it; an inbound one waits for `accept` (12-node.md, rule 12; 15-link.md,
    /// rule 16).
    fn connected(&mut self, key: ConnKey, at: Instant) {
        let now = at.saturating_duration_since(self.epoch);
        let Some(c) = self.conns.get_mut(&key) else {
            return;
        };
        c.established = true;
        let linked = c.peer_addr.and_then(|p| self.link.node_of(p));
        if !c.dialed {
            let tls = c.quinn.as_ref().and_then(|(_, q)| {
                let certs = q.crypto_session().peer_identity()?;
                let certs = certs.downcast::<Vec<CertificateDer<'static>>>().ok()?;
                tls::node_id_from_spki(certs.first()?)
            });
            // Rule 16: TLS must prove the key the link session ran with.
            if tls.is_none() || tls != linked {
                tracing::warn!(?tls, ?linked, "tls key is not the link peer's: closed");
                c.refuse_identity(at, &mut self.out);
                return;
            }
            c.peer = tls;
        }
        let Some(peer) = c.peer else {
            return;
        };
        if let Some(addr) = c.peer_addr {
            self.link.hold(now, addr);
            c.linked = true;
            if let Some(status) = self.link.status(addr) {
                c.seed_link(&status);
            }
        }
        if c.dialed {
            let (link, datagram_max) = (c.link(), c.datagram_max());
            for id in c.dialers.drain(..) {
                c.handles = c.handles.saturating_add(1);
                let conn = NewConn {
                    key,
                    peer,
                    link,
                    datagram_max,
                };
                self.out.push(Output::Reply {
                    id,
                    value: Value::Conn(Ok(conn)),
                });
            }
            return;
        }
        // Access control is the host's job (device list), not L1's. A live connection the
        // reuse table holds stays there (D4).
        let held = self.reuse.get(&peer).copied();
        let live = held.is_some_and(|k| self.conns.get(&k).is_some_and(|c| c.lost.is_none()));
        if !live {
            self.reuse.insert(peer, key);
        }
        self.accepted.push_back(key);
        tracing::debug!(?peer, "quic accepted");
    }

    fn lost(&mut self, key: ConnKey, reason: ConnectionError) {
        let Some(c) = self.conns.get_mut(&key) else {
            return;
        };
        let dialing = c.dialed && !c.established;
        let err = match reason {
            ConnectionError::TransportError(e)
                if dialing && e.code == TransportErrorCode::crypto(ALERT_ACCESS_DENIED) =>
            {
                tracing::warn!(peer = ?c.peer, "dialed peer presented another key");
                TransportError::IdentityMismatch
            }
            ConnectionError::ApplicationClosed(ref close)
                if c.dialed && close.error_code == super::CLOSE_IDENTITY =>
            {
                tracing::warn!(peer = ?c.peer, "the peer saw another tls key than the link's");
                TransportError::IdentityMismatch
            }
            other => conn_err(other),
        };
        tracing::debug!(code = err.code(), "connection lost");
        c.fail(err, &mut self.out);
        self.unreuse(key);
        self.accepted.retain(|k| *k != key);
    }

    /// Takes `key` out of the reuse table, if it is there (D4).
    pub(super) fn unreuse(&mut self, key: ConnKey) {
        self.reuse.retain(|_, k| *k != key);
    }

    /// Gives queued inbound connections to waiting `accept`s.
    pub(super) fn serve_acceptors(&mut self) {
        while !self.acceptors.is_empty() {
            let Some(key) = self.accepted.pop_front() else {
                return;
            };
            let Some(c) = self.conns.get_mut(&key).filter(|c| c.lost.is_none()) else {
                continue;
            };
            let Some(peer) = c.peer else {
                continue;
            };
            let Some(id) = self.acceptors.pop_front() else {
                return;
            };
            c.handles = c.handles.saturating_add(1);
            let conn = NewConn {
                key,
                peer,
                link: c.link(),
                datagram_max: c.datagram_max(),
            };
            self.out.push(Output::Reply {
                id,
                value: Value::Conn(Ok(conn)),
            });
        }
    }

    /// Closes every connection with the generic close (one closed before keeps its code)
    /// and waits for the peers to be told, at most [`SHUTDOWN_WAIT`] (rule 22).
    pub(super) fn start_drain(&mut self, at: Instant, waiter: Option<CallId>) {
        let drain = self.drain.get_or_insert_with(|| Drain {
            until: at.checked_add(SHUTDOWN_WAIT).unwrap_or(at),
            waiters: Vec::new(),
        });
        drain.waiters.extend(waiter);
        for c in self.conns.values_mut() {
            c.close(at, CloseReason::Done, &mut self.out);
        }
        self.reuse.clear();
        for (id, _) in std::mem::take(&mut self.sessions).into_values() {
            self.out.push(Output::Reply {
                id,
                value: Value::Conn(Err(TransportError::Closed)),
            });
        }
        for id in self.acceptors.drain(..) {
            self.out.push(Output::Reply {
                id,
                value: Value::Conn(Err(TransportError::Closed)),
            });
        }
    }

    /// The last handle gone starts a drain (rule 20); a drain ends when every connection
    /// drained or its wait passed, with `Exit`.
    pub(super) fn check_drain(&mut self, at: Instant) {
        if self.exited {
            return;
        }
        if self.drain.is_none() && !self.transport_alive && self.conns.values().all(|c| c.unheld())
        {
            tracing::debug!("last handle gone: drain");
            self.start_drain(at, None);
        }
        let Some(drain) = &self.drain else {
            return;
        };
        let told = self.conns.values().all(|c| c.quinn.is_none());
        if told || at >= drain.until {
            for id in self.drain.take().into_iter().flat_map(|d| d.waiters) {
                self.out.push(Output::Reply {
                    id,
                    value: Value::Done(Ok(())),
                });
            }
            self.exited = true;
            self.out.push(Output::Exit);
        }
    }
}

/// Maps a quinn-proto connection error to the transport's.
pub(crate) fn conn_err(e: ConnectionError) -> TransportError {
    use ConnectionError as E;
    match e {
        E::TimedOut => TransportError::Unreachable,
        E::ApplicationClosed(ref close) if close.error_code == super::CLOSE_REFUSED => {
            TransportError::Refused
        }
        E::LocallyClosed | E::ApplicationClosed(_) | E::ConnectionClosed(_) | E::Reset => {
            TransportError::Closed
        }
        E::VersionMismatch | E::TransportError(_) | E::CidsExhausted => {
            TransportError::Io(e.to_string())
        }
    }
}
