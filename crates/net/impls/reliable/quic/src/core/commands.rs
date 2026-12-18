use super::{CLOSE_DONE, CLOSE_REFUSED, ConnState, QuicCore, SHUTDOWN_WAIT};
use crate::command::{Command, ConnKey, ConnTicket, Reply};
use crate::identity::SERVER_NAME;
use bytes::Bytes;
use lattice_link_contract::{NodeId, PeerLink};
use lattice_reliable_contract::{CloseReason, ReliableError};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

impl<L: PeerLink> QuicCore<L> {
    pub(super) fn command(&mut self, now: Duration, command: Command) {
        match command {
            Command::Connect { peer, reply } => self.connect_command(now, peer, reply),
            Command::Accept { reply } => self.accept_command(reply),
            Command::Requeue { conn } => self.requeue_command(conn),
            Command::OpenBi { conn, reply } => self.conn_command(conn, reply, ConnState::open_bi),
            Command::AcceptBi { conn, reply } => {
                self.conn_command(conn, reply, ConnState::accept_bi);
            }
            Command::Write {
                stream,
                bytes,
                reply,
            } => self.write_command(stream, bytes, reply),
            Command::Read { stream, len, reply } => self.read_command(stream, len, reply),
            Command::Finish { stream } => self.stream_command(stream, ConnState::finish),
            Command::Reset { stream } => self.stream_command(stream, ConnState::reset),
            Command::Close { conn, reason } => self.close_command(now, conn, reason),
            Command::Shutdown { reply } => self.shutdown_command(now, reply),
        }
    }

    fn conn_command(
        &mut self,
        conn: ConnKey,
        reply: Reply<crate::command::StreamKey>,
        operation: fn(&mut ConnState, Reply<crate::command::StreamKey>),
    ) {
        if let Some(state) = self.conns.get_mut(&conn) {
            operation(state, reply);
        } else {
            let _unused = reply.send(Err(ReliableError::Closed));
        }
    }

    fn write_command(&mut self, stream: crate::command::StreamKey, bytes: Bytes, reply: Reply<()>) {
        if let Some(state) = self.conns.get_mut(&stream.conn) {
            state.write(stream.id, bytes, reply);
        } else {
            let _unused = reply.send(Err(ReliableError::Closed));
        }
    }

    fn read_command(
        &mut self,
        stream: crate::command::StreamKey,
        len: usize,
        reply: Reply<Option<Bytes>>,
    ) {
        if let Some(state) = self.conns.get_mut(&stream.conn) {
            state.read(stream.id, len, reply);
        } else {
            let _unused = reply.send(Err(ReliableError::Closed));
        }
    }

    fn stream_command(
        &mut self,
        stream: crate::command::StreamKey,
        operation: fn(&mut ConnState, quinn_proto::StreamId),
    ) {
        if let Some(state) = self.conns.get_mut(&stream.conn) {
            operation(state, stream.id);
        }
    }

    pub(super) fn connect_command(
        &mut self,
        now: Duration,
        peer: NodeId,
        reply: Reply<ConnTicket>,
    ) {
        if peer == self.link.local_id() {
            let _unused = reply.send(Err(ReliableError::Refused));
            return;
        }
        if self.shutdown {
            let _unused = reply.send(Err(ReliableError::Closed));
            return;
        }
        if self.link.is_pinned(peer) {
            self.pinned_seen.insert(peer);
        }
        let outbound = self
            .conns
            .iter_mut()
            .find(|(_, state)| state.attributed == peer && state.dialed && state.lost.is_none());
        if let Some((key, state)) = outbound {
            if state.ready {
                let _unused = reply.send(Ok(ConnTicket { key: *key, peer }));
            } else if state.redialed {
                // RL-27: a failed re-dial attempt does not fail this connect.
                self.wait_for_redial(peer, reply);
            } else {
                // A connect joining the first dial shares its outcome.
                state.dialers.push(reply);
            }
            return;
        }
        if let Some(key) = self.established_inbound(peer) {
            let _unused = reply.send(Ok(ConnTicket { key, peer }));
            return;
        }
        if self.wanted.contains(&peer) {
            // RL-27: the scheduled re-dial serves this connect; no own dial.
            self.wait_for_redial(peer, reply);
            return;
        }
        // An inbound handshake does not suppress an explicit dial: both sides may
        // dial simultaneously, and RL-10/RL-11 resolve the duplicate only after
        // both handshakes complete.
        match self.start_connect(peer, now) {
            Ok(key) => {
                // RL-15: an `Unreachable` dial is re-dialed like a drop.
                self.wanted.insert(peer);
                if let Some(state) = self.conns.get_mut(&key) {
                    state.dialers.push(reply);
                }
            }
            Err(error) => {
                let _unused = reply.send(Err(error));
            }
        }
    }

    /// Queues a connect for the re-dialed connection, forgetting cancelled ones.
    fn wait_for_redial(&mut self, peer: NodeId, reply: Reply<ConnTicket>) {
        let waiters = self.redial_waiters.entry(peer).or_default();
        waiters.retain(|waiter| !waiter.is_closed());
        waiters.push(reply);
    }

    fn established_inbound(&self, peer: NodeId) -> Option<ConnKey> {
        self.conns
            .iter()
            .find(|(_, state)| {
                state.attributed == peer && !state.dialed && state.ready && state.lost.is_none()
            })
            .map(|(key, _)| *key)
    }

    pub(super) fn start_connect(
        &mut self,
        peer: NodeId,
        now: Duration,
    ) -> Result<ConnKey, ReliableError> {
        let remote = self.vaddr(peer);
        let config = self.tls.client_config(peer)?;
        let at = self.at(now);
        let (handle, conn) = self
            .endpoint
            .connect(at, config, remote, SERVER_NAME)
            .map_err(|error| ReliableError::Io(error.to_string()))?;
        Ok(self.insert(handle, conn, peer, true, at))
    }

    pub(super) fn accept_command(&mut self, reply: Reply<ConnTicket>) {
        if self.shutdown {
            let _unused = reply.send(Err(ReliableError::Closed));
            return;
        }
        // Waiters whose accept future was dropped hold no receiver; forget
        // them so cancelled accepts never accumulate.
        self.acceptors.retain(|waiter| !waiter.is_closed());
        self.acceptors.push_back(reply);
        self.serve_acceptors();
    }

    fn requeue_command(&mut self, key: ConnKey) {
        let live = self
            .conns
            .get(&key)
            .is_some_and(|state| state.lost.is_none() && state.peer.is_some());
        if live && !self.accepted.contains(&key) {
            self.accepted.push_front(key);
            self.serve_acceptors();
        }
    }

    pub(super) fn serve_acceptors(&mut self) {
        while !self.acceptors.is_empty() {
            let Some(key) = self.accepted.pop_front() else {
                return;
            };
            let Some(state) = self.conns.get_mut(&key) else {
                continue;
            };
            if state.lost.is_some() {
                continue;
            }
            let Some(peer) = state.peer else {
                continue;
            };
            let Some(reply) = self.acceptors.pop_front() else {
                self.accepted.push_front(key);
                return;
            };
            // A waiter cancelled since registering gets nothing; the
            // connection goes back to the front for the next waiter.
            if reply.send(Ok(ConnTicket { key, peer })).is_err() {
                self.accepted.push_front(key);
            }
        }
    }

    pub(super) fn close_command(&mut self, now: Duration, key: ConnKey, reason: CloseReason) {
        let at = self.at(now);
        if let Some(state) = self.conns.get_mut(&key) {
            let peer = state.attributed;
            Self::close_conn(state, at, reason);
            self.stop_redial(peer, ReliableError::Closed);
        }
    }

    /// Ends re-dialing `peer` (RL-26) and fails its waiting connects.
    pub(super) fn stop_redial(&mut self, peer: NodeId, error: ReliableError) {
        self.wanted.remove(&peer);
        self.redial.remove(&peer);
        for reply in self.redial_waiters.remove(&peer).unwrap_or_default() {
            let _unused = reply.send(Err(error.clone()));
        }
    }

    /// Closes active connections and stops re-dialing for peers that are no
    /// longer pinned (RL-7, RL-26).
    pub(super) fn sync_pins(&mut self, now: Duration) {
        let mut unpinned = Vec::new();
        for state in self.conns.values() {
            let peer = state.attributed;
            if self.link.is_pinned(peer) {
                self.pinned_seen.insert(peer);
            } else if state.lost.is_none()
                && (state.established || !state.dialed || self.pinned_seen.contains(&peer))
            {
                unpinned.push(peer);
            }
        }
        for peer in self.wanted.iter().chain(self.redial.keys()) {
            if self.link.is_pinned(*peer) {
                self.pinned_seen.insert(*peer);
            } else if self.pinned_seen.contains(peer) {
                unpinned.push(*peer);
            }
        }
        unpinned.sort();
        unpinned.dedup();
        for peer in unpinned {
            self.close_unpinned_peer(now, peer);
        }
    }

    pub(super) fn close_unpinned_peer(&mut self, now: Duration, peer: NodeId) {
        self.pinned_seen.remove(&peer);
        let at = self.at(now);
        let mut closed_keys = Vec::new();
        for (key, state) in &mut self.conns {
            if state.attributed == peer && state.lost.is_none() {
                Self::close_conn(state, at, CloseReason::Done);
                closed_keys.push(*key);
            }
        }
        if !closed_keys.is_empty() {
            self.accepted.retain(|key| !closed_keys.contains(key));
        }
        self.stop_redial(peer, ReliableError::Closed);
    }

    pub(super) fn close_conn(state: &mut ConnState, at: Instant, reason: CloseReason) {
        let (code, bytes) = match reason {
            CloseReason::Done => (CLOSE_DONE, b"done".as_slice()),
            CloseReason::Refused => (CLOSE_REFUSED, b"refused".as_slice()),
        };
        if let Some((_, conn)) = &mut state.quinn {
            conn.close(at, code, Bytes::copy_from_slice(bytes));
        }
        state.fail(ReliableError::Closed);
    }

    pub(super) fn shutdown_command(&mut self, now: Duration, reply: oneshot::Sender<()>) {
        if !self.shutdown {
            self.shutdown = true;
            self.shutdown_started = Some(now);
            let at = self.at(now);
            for state in self.conns.values_mut() {
                state.fail(ReliableError::Closed);
                Self::close_conn(state, at, CloseReason::Done);
            }
            for reply in self.acceptors.drain(..) {
                let _unused = reply.send(Err(ReliableError::Closed));
            }
            for reply in std::mem::take(&mut self.redial_waiters)
                .into_values()
                .flatten()
            {
                let _unused = reply.send(Err(ReliableError::Closed));
            }
        }
        self.shutdown_waiters.push(reply);
        self.finish_shutdown(now);
    }

    pub(super) fn finish_shutdown(&mut self, now: Duration) {
        if !self.shutdown || self.shutdown_waiters.is_empty() {
            return;
        }
        let started = self.shutdown_started.unwrap_or(Duration::ZERO);
        let drained = self.conns.values().all(|state| state.quinn.is_none());
        let expired = now.saturating_sub(started) >= SHUTDOWN_WAIT;
        if self.conns.is_empty() || drained || expired {
            for reply in self.shutdown_waiters.drain(..) {
                let _unused = reply.send(());
            }
        }
    }
}
