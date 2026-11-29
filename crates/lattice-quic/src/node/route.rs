//! Datagrams in and out through `NetCore` (12-node.md, rules 8–13; 10-netcore.md).
//!
//! In: a relay message goes to the probes, then to `NetCore`; a `RECV` reaches quinn-proto
//! from the peer's virtual address. Out: a transmit to a virtual address is wrapped in
//! `SEND` on the peer's route; its ack-eliciting frames feed `NetCore`'s `Tick`.

use super::{ConnKey, Node, Output, Transmit};
use crate::netcore::{Action, Event, FailKind, Status};
use bytes::BytesMut;
use lattice_key::NodeId;
use lattice_relay_proto::{Datagram, SEND_HEADER_LEN, classify};
use lattice_transport::{PathInfo, PathKind};
use quinn_proto::FrameStats;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

/// Frames that make a packet ack-eliciting: all but ACK, PADDING (not counted) and
/// CONNECTION_CLOSE (RFC 9002, section 2; 12-node.md, rule 11).
fn eliciting(s: &FrameStats) -> u64 {
    let counts = [
        s.ack_frequency,
        s.crypto,
        s.data_blocked,
        s.datagram,
        u64::from(s.handshake_done),
        s.immediate_ack,
        s.max_data,
        s.max_stream_data,
        s.max_streams_bidi,
        s.max_streams_uni,
        s.new_connection_id,
        s.new_token,
        s.path_challenge,
        s.path_response,
        s.ping,
        s.reset_stream,
        s.retire_connection_id,
        s.stream_data_blocked,
        s.streams_blocked_bidi,
        s.streams_blocked_uni,
        s.stop_sending,
        s.stream,
    ];
    counts.iter().fold(0u64, |a, b| a.wrapping_add(*b))
}

impl Node {
    /// One datagram read: relay messages to the probes and `NetCore`, QUIC to quinn-proto
    /// (01-transport.md, Paths rules 1, 3 and 10).
    pub(super) fn datagram(&mut self, at: Instant, from: SocketAddr, mut bytes: BytesMut) {
        match classify(&bytes) {
            Datagram::Relay => {
                if self.probe_answered(from, &bytes) {
                    return;
                }
                let packet = self.core(
                    at,
                    Event::Recv {
                        from,
                        bytes: &bytes,
                    },
                );
                let Some((src, range)) = packet else {
                    return;
                };
                let Some(vaddr) = self.vaddrs.addr_of(src) else {
                    // No free virtual address: the peer is dropped (Paths rule 9).
                    return;
                };
                let mut quic = bytes.split_off(range.start);
                quic.truncate(range.len());
                self.quic(at, vaddr, quic);
                self.adopt(at, src, from);
            }
            Datagram::Quic => self.quic(at, from, bytes),
            Datagram::Unknown => {}
        }
    }

    /// An inbound connection through the relay at `via` is up: `NetCore` tracks its peer
    /// from now on (10-netcore.md, rules 7 and 10). Peers with no connection stay untracked.
    fn adopt(&mut self, at: Instant, src: NodeId, via: SocketAddr) {
        if self.netcore.tracks(src) {
            return;
        }
        let live = self.conns.values().any(|c| {
            c.peer == Some(src)
                && c.kind == PathKind::Relay
                && c.lost.is_none()
                && c.quinn.is_some()
        });
        if live {
            let now = at.saturating_duration_since(self.epoch);
            self.netcore.route(now, src, via);
        }
    }

    /// Feeds one event to `NetCore` and carries out its actions in order (rule 2).
    pub(super) fn core(
        &mut self,
        at: Instant,
        event: Event<'_>,
    ) -> Option<(NodeId, std::ops::Range<usize>)> {
        let now = at.saturating_duration_since(self.epoch);
        let step = self.netcore.handle(now, self.wall_ms, event);
        for action in step.actions {
            match action {
                Action::Send { to, bytes } => self.relay_out.push_back(Transmit { to, bytes }),
                Action::Status(s) => self.status(s),
            }
        }
        step.packet
    }

    /// `Tick` when `NetCore`'s deadline or a first ack-eliciting send is due (10-netcore.md,
    /// rule 10; 12-node.md, rule 11).
    pub(super) fn core_tick(&mut self, at: Instant) {
        let now = at.saturating_duration_since(self.epoch);
        let due = self.tick_at.is_some_and(|t| t <= now)
            || self.netcore.deadline().is_some_and(|d| d <= now);
        if !due {
            return;
        }
        self.tick_at = None;
        let sent: Vec<NodeId> = std::mem::take(&mut self.sent).into_iter().collect();
        self.core(at, Event::Tick { sent: &sent });
    }

    /// A UDP send failed: loss for quinn-proto, an event for `NetCore` (rule 7).
    pub(super) fn send_failed(&mut self, at: Instant, to: SocketAddr, kind: std::io::ErrorKind) {
        tracing::debug!(%to, ?kind, "send failed: treated as loss");
        let kind = FailKind::of(kind);
        self.core(at, Event::SendFailed { to, kind });
    }

    /// Rules 12–13: the route and the poke of every connection to the peer.
    fn status(&mut self, s: Status) {
        for c in self.conns.values_mut() {
            if c.peer != Some(s.peer) || c.kind != PathKind::Relay {
                continue;
            }
            let Some((_, q)) = &mut c.quinn else {
                continue;
            };
            if s.poke && c.established {
                q.ping();
            }
            if c.established {
                let path = PathInfo::new(PathKind::Relay, q.rtt());
                self.out.push(Output::Publish { conn: c.key, path });
            }
        }
        tracing::trace!(peer = ?s.peer, via = %s.via, healthy = s.healthy, poke = s.poke, "link status");
    }

    /// The next transmit of `key`: direct as is, to a virtual address wrapped in `SEND`
    /// on the route `NetCore` holds now (rule 10). A transmit with no route is dropped;
    /// quinn-proto retransmits it.
    pub(super) fn transmit_of(&mut self, key: ConnKey, at: Instant) -> Option<Transmit> {
        let now = at.saturating_duration_since(self.epoch);
        let got = loop {
            let c = self.conns.get_mut(&key)?;
            let (_, conn) = c.quinn.as_mut()?;
            let before = eliciting(&conn.stats().frame_tx);
            self.buf.clear();
            let Some(t) = conn.poll_transmit(at, 1, &mut self.buf) else {
                break None;
            };
            let after = eliciting(&conn.stats().frame_tx);
            let bytes = self.buf.get(..t.size).unwrap_or_default();
            let Some(peer) = self.vaddrs.node_at(t.destination) else {
                break Some(Transmit {
                    to: t.destination,
                    bytes: bytes.to_vec(),
                });
            };
            let mut out = Vec::with_capacity(SEND_HEADER_LEN.saturating_add(bytes.len()));
            let to = self.netcore.wrap_send(peer, bytes, &mut out);
            if after != before {
                self.ack_eliciting(peer, now);
            }
            if let Some(to) = to {
                break Some(Transmit { to, bytes: out });
            }
        };
        self.endpoint_events(key);
        got
    }

    /// Rule 11: the peer goes into the next `Tick.sent`; the first one to a peer without
    /// unanswered sends makes that `Tick` due now.
    fn ack_eliciting(&mut self, peer: NodeId, now: Duration) {
        self.sent.insert(peer);
        if self.tick_at.is_none() && self.netcore.needs_tick(peer) {
            self.tick_at = Some(now);
        }
    }
}
