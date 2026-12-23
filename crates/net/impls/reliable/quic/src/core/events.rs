use super::{CLOSE_DONE, CLOSE_IDENTITY, CLOSE_REFUSED, QuicCore, map_connection_error};
use crate::PairingEvent;
use crate::command::{ConnKey, ConnTicket};
use crate::identity::{HANDSHAKE_TIMEOUT, REDIAL_INTERVAL};
use crate::tls::node_id_from_spki;
use bytes::Bytes;
use lattice_link_contract::{NodeId, PeerLink};
use lattice_reliable_contract::ReliableError;
use quinn_proto::rustls::pki_types::CertificateDer;
use quinn_proto::{ConnectionError, Event, StreamEvent};
use std::time::{Duration, Instant};

impl<L: PeerLink> QuicCore<L> {
    pub(super) fn process_timers(&mut self, now: Duration) {
        let at = self.at(now);
        let keys: Vec<ConnKey> = self.conns.keys().copied().collect();
        for key in keys {
            self.drive_quic_timeout(key, at);
            self.expire_handshake(key, now, at);
        }
    }

    fn drive_quic_timeout(&mut self, key: ConnKey, at: Instant) {
        if let Some(state) = self.conns.get_mut(&key)
            && let Some((_, conn)) = &mut state.quinn
            && conn.poll_timeout().is_some_and(|deadline| deadline <= at)
        {
            conn.handle_timeout(at);
        }
    }

    fn expire_handshake(&mut self, key: ConnKey, now: Duration, at: Instant) {
        let expired = self.conns.get(&key).is_some_and(|state| {
            !state.established
                && state.lost.is_none()
                && state
                    .born
                    .checked_add(HANDSHAKE_TIMEOUT)
                    .is_some_and(|deadline| deadline <= at)
        });
        if !expired {
            return;
        }
        let Some(peer) = self.conns.get(&key).map(|state| state.attributed) else {
            return;
        };
        if let Some(state) = self.conns.get_mut(&key) {
            let error = if state.dialed {
                ReliableError::Unreachable
            } else {
                ReliableError::Closed
            };
            state.fail(error);
            if let Some((_, conn)) = &mut state.quinn {
                conn.close(at, CLOSE_REFUSED, Bytes::from_static(b"handshake timeout"));
            }
        }
        // A local close emits no loss event, so the timeout schedules RL-15.
        self.schedule_redial(peer, now);
        self.complete_deferred(peer, now);
    }

    pub(super) fn process_redials(&mut self, now: Duration) {
        let due: Vec<NodeId> = self
            .redial
            .iter()
            .filter_map(|(peer, deadline)| (*deadline <= now).then_some(*peer))
            .collect();
        // Connects cancelled while waiting for a re-dial never accumulate.
        self.redial_waiters.retain(|_, waiters| {
            waiters.retain(|waiter| !waiter.is_closed());
            !waiters.is_empty()
        });
        for peer in due {
            self.redial.remove(&peer);
            let live = self
                .conns
                .values()
                .any(|state| state.attributed == peer && state.lost.is_none());
            if live || self.shutdown || !self.wanted.contains(&peer) {
                continue;
            }
            match self.start_connect(peer, now) {
                Ok(key) => {
                    if let Some(state) = self.conns.get_mut(&key) {
                        state.redialed = true;
                    }
                }
                Err(_) => {
                    self.redial
                        .insert(peer, now.saturating_add(REDIAL_INTERVAL));
                }
            }
        }
    }

    pub(super) fn pump_connections(&mut self, now: Duration) {
        let keys: Vec<ConnKey> = self.conns.keys().copied().collect();
        for key in keys {
            let mut events = Vec::new();
            if let Some(state) = self.conns.get_mut(&key)
                && let Some((_, conn)) = &mut state.quinn
            {
                while let Some(event) = conn.poll() {
                    events.push(event);
                }
            }
            self.endpoint_events(key);
            for event in events {
                self.connection_event(key, now, event);
            }
            if let Some(state) = self.conns.get_mut(&key)
                && state.lost.is_none()
            {
                state.serve_open_bi();
                state.serve_accept_bi();
                let streams: Vec<quinn_proto::StreamId> = state.streams.keys().copied().collect();
                for stream in streams {
                    state.serve_write(stream);
                    state.serve_read(stream);
                }
            }
            self.remove_drained(key);
        }
        self.serve_acceptors();
    }

    pub(super) fn endpoint_events(&mut self, key: ConnKey) {
        let mut drained = false;
        let mut events = Vec::new();
        if let Some(state) = self.conns.get_mut(&key)
            && let Some((handle, conn)) = &mut state.quinn
        {
            while let Some(event) = conn.poll_endpoint_events() {
                drained |= event.is_drained();
                events.push((*handle, event));
            }
        }
        for (handle, event) in events {
            let response = self.endpoint.handle_event(handle, event);
            if let Some(response) = response
                && let Some(state) = self.conns.get_mut(&key)
                && let Some((_, conn)) = &mut state.quinn
            {
                conn.handle_event(response);
            }
        }
        if drained && let Some(state) = self.conns.get_mut(&key) {
            if let Some((handle, _)) = &state.quinn {
                self.by_handle.remove(&handle.0);
            }
            state.quinn = None;
        }
    }

    pub(super) fn connection_event(&mut self, key: ConnKey, now: Duration, event: Event) {
        match event {
            Event::Connected => self.connected(key, now),
            Event::ConnectionLost { reason } => self.connection_lost(key, now, reason),
            Event::Stream(StreamEvent::Opened {
                dir: quinn_proto::Dir::Bi,
            }) => {
                if let Some(state) = self.conns.get_mut(&key) {
                    state.serve_accept_bi();
                }
            }
            Event::Stream(StreamEvent::Readable { id }) => {
                if let Some(state) = self.conns.get_mut(&key)
                    && let Some(stream) = state.streams.get_mut(&id)
                {
                    stream.readable = true;
                }
            }
            Event::Stream(StreamEvent::Writable { id }) => {
                if let Some(state) = self.conns.get_mut(&key) {
                    state.serve_write(id);
                }
            }
            Event::Stream(StreamEvent::Available {
                dir: quinn_proto::Dir::Bi,
            }) => {
                if let Some(state) = self.conns.get_mut(&key) {
                    state.serve_open_bi();
                }
            }
            Event::Stream(StreamEvent::Stopped { id, .. }) => {
                if let Some(state) = self.conns.get_mut(&key) {
                    state.reset(id);
                }
            }
            _ => {}
        }
    }

    pub(super) fn connected(&mut self, key: ConnKey, now: Duration) {
        let at = self.at(now);
        let Some(state) = self.conns.get_mut(&key) else {
            return;
        };
        let tls_peer = state.quinn.as_ref().and_then(|(_, conn)| {
            let identity = conn.crypto_session().peer_identity()?;
            let certs = identity.downcast::<Vec<CertificateDer<'static>>>().ok()?;
            node_id_from_spki(certs.first()?)
        });
        state.established = true;
        if tls_peer != Some(state.attributed) {
            if let Some((_, conn)) = &mut state.quinn {
                conn.close(at, CLOSE_IDENTITY, Bytes::from_static(b"identity"));
            }
            state.fail(ReliableError::Auth);
            return;
        }
        if !self.link.is_pinned(state.attributed) {
            let peer = state.attributed;
            if let Some((_, conn)) = &mut state.quinn {
                conn.close(at, CLOSE_REFUSED, Bytes::from_static(b"unpinned"));
            }
            state.fail(ReliableError::Closed);
            self.pinned_seen.remove(&peer);
            self.stop_redial(peer, ReliableError::Closed);
            return;
        }
        state.peer = Some(state.attributed);
        let peer = state.attributed;
        let dialed = state.dialed;
        if dialed {
            self.wanted.insert(peer);
        }
        // RL-10: when both directions are in flight, neither dial completes
        // before the second handshake gives RL-11 enough evidence to choose.
        let unresolved_duplicate = self.conns.values().any(|other| {
            other.key != key
                && other.attributed == peer
                && !other.established
                && other.lost.is_none()
        });
        if unresolved_duplicate {
            return;
        }
        self.complete_established(key, peer, at);
    }

    fn complete_deferred(&mut self, peer: NodeId, now: Duration) {
        let at = self.at(now);
        let keys: Vec<ConnKey> = self
            .conns
            .iter()
            .filter_map(|(key, state)| {
                (state.attributed == peer && state.established && state.lost.is_none())
                    .then_some(*key)
            })
            .collect();
        for key in keys {
            let unresolved_duplicate = self.conns.values().any(|other| {
                other.key != key
                    && other.attributed == peer
                    && !other.established
                    && other.lost.is_none()
            });
            if !unresolved_duplicate {
                self.complete_established(key, peer, at);
            }
        }
    }

    fn complete_established(&mut self, key: ConnKey, peer: NodeId, at: Instant) {
        self.resolve_simultaneous(key, peer, at);
        let still_live = self
            .conns
            .get(&key)
            .is_some_and(|state| state.lost.is_none());
        if !still_live {
            return;
        }
        if self.awaiting.remove(&peer) {
            self.push_pairing(PairingEvent::Connected { peer });
        }
        if let Some(state) = self.conns.get_mut(&key) {
            state.ready = true;
            let ticket = ConnTicket { key, peer };
            for reply in state.dialers.drain(..) {
                let _unused = reply.send(Ok(ticket));
            }
            for reply in self.redial_waiters.remove(&peer).unwrap_or_default() {
                let _unused = reply.send(Ok(ticket));
            }
            if !state.dialed && !self.accepted.contains(&key) {
                self.accepted.push_back(key);
            }
        }
    }

    pub(super) fn resolve_simultaneous(&mut self, key: ConnKey, peer: NodeId, at: Instant) {
        let Some(other) = self.established_duplicate(key, peer) else {
            return;
        };
        let Some((winner, loser)) = self.resolution_winner(key, other, peer) else {
            return;
        };
        self.move_duplicate_dialers(loser, winner, peer);
        self.close_duplicate(loser, peer, at);
    }

    fn established_duplicate(&self, key: ConnKey, peer: NodeId) -> Option<ConnKey> {
        self.conns.iter().find_map(|(other, state)| {
            (*other != key && state.attributed == peer && state.established && state.lost.is_none())
                .then_some(*other)
        })
    }

    fn resolution_winner(
        &self,
        key: ConnKey,
        other: ConnKey,
        peer: NodeId,
    ) -> Option<(ConnKey, ConnKey)> {
        let current_dialed = self.conns.get(&key)?.dialed;
        if current_dialed == self.conns.get(&other)?.dialed {
            // RL-28: the same side dialed both, so it no longer holds the older one.
            return Some((key.max(other), key.min(other)));
        }
        let local = self.link.local_id();
        let current_wins = if local < peer {
            current_dialed
        } else {
            !current_dialed
        };
        Some(if current_wins {
            (key, other)
        } else {
            (other, key)
        })
    }

    fn move_duplicate_dialers(&mut self, loser: ConnKey, winner: ConnKey, peer: NodeId) {
        let mut moved = Vec::new();
        if let Some(state) = self.conns.get_mut(&loser) {
            moved.append(&mut state.dialers);
        }
        // RL-27: connects waiting for a re-dial take the surviving connection too.
        moved.extend(self.redial_waiters.remove(&peer).unwrap_or_default());
        if let Some(state) = self.conns.get_mut(&winner) {
            state.dialers.append(&mut moved);
            if !state.established {
                return;
            }
            for reply in state.dialers.drain(..) {
                let _unused = reply.send(Ok(ConnTicket { key: winner, peer }));
            }
        }
    }

    fn close_duplicate(&mut self, loser: ConnKey, peer: NodeId, at: Instant) {
        if let Some(state) = self.conns.get_mut(&loser) {
            if state.dialed {
                self.wanted.remove(&peer);
                self.redial.remove(&peer);
            }
            if let Some((_, conn)) = &mut state.quinn {
                conn.close(at, CLOSE_DONE, Bytes::from_static(b"duplicate"));
            }
            // Streams on the duplicate are reset by closing the connection; their
            // callers observe Closed rather than silently moving to another stream.
            state.fail(ReliableError::Closed);
        }
    }

    pub(super) fn connection_lost(&mut self, key: ConnKey, now: Duration, reason: ConnectionError) {
        let Some(state) = self.conns.get_mut(&key) else {
            return;
        };
        let peer = state.attributed;
        let dialing = state.dialed && !state.established;
        let error = map_connection_error(&reason, dialing);
        state.fail(error.clone());
        self.accepted.retain(|accepted| *accepted != key);
        if dialing && error == ReliableError::Auth {
            // A re-dial must not retry authentication with unchanged credentials.
            self.stop_redial(peer, ReliableError::Auth);
        }
        self.schedule_redial(peer, now);
        self.complete_deferred(peer, now);
    }

    /// Schedules the RL-15 re-dial of a wanted peer left without a live connection.
    fn schedule_redial(&mut self, peer: NodeId, now: Duration) {
        let has_live = self
            .conns
            .values()
            .any(|state| state.attributed == peer && state.lost.is_none());
        if self.wanted.contains(&peer) && !has_live && !self.shutdown {
            self.redial
                .entry(peer)
                .or_insert_with(|| now.saturating_add(REDIAL_INTERVAL));
        }
    }

    pub(super) fn remove_drained(&mut self, key: ConnKey) {
        if let Some(state) = self.conns.get_mut(&key)
            && state.quinn.is_none()
        {
            state.fail(ReliableError::Closed);
        }
        let remove = self.conns.get(&key).is_some_and(|state| {
            state.quinn.is_none()
                && state
                    .streams
                    .values()
                    .all(|stream| stream.writes.is_empty() && stream.reads.is_empty())
        });
        if remove {
            self.conns.remove(&key);
            self.accepted.retain(|accepted| *accepted != key);
        }
    }

    pub(super) fn pump_transmits(&mut self, now: Duration) {
        let at = self.at(now);
        let keys: Vec<ConnKey> = self.conns.keys().copied().collect();
        for key in keys {
            while let Some(state) = self.conns.get_mut(&key) {
                let Some((_, conn)) = &mut state.quinn else {
                    break;
                };
                self.buf.clear();
                let Some(transmit) = conn.poll_transmit(at, 1, &mut self.buf) else {
                    break;
                };
                let Some(bytes) = self.buf.get(..transmit.size).map(<[u8]>::to_vec) else {
                    continue;
                };
                let Some(peer) = self.peers.get(&transmit.destination).copied() else {
                    continue;
                };
                self.send_quic_datagram(now, peer, &bytes);
            }
            self.endpoint_events(key);
        }
    }
}
