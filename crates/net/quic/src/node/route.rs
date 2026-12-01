//! Datagrams in and out through `NetCore` (12-node.md, rules 8–13; 10-netcore.md).
//!
//! In: a relay message goes to the probes, then to `NetCore`; a `RECV` of QUIC reaches
//! quinn-proto from the peer's virtual address. Out: a transmit to a virtual address is
//! wrapped in `SEND` on the peer's current path.

use super::{ConnKey, Node, Transmit};
use crate::core::netcore::{Action, Event, FailKind, Status};
use crate::tls::SURVIVE_OUTAGE;
use bytes::BytesMut;
use lattice_key::NodeId;
use lattice_relay_proto::{Datagram, SEND_HEADER_LEN, classify};
use lattice_transport::PathKind;
use std::net::SocketAddr;
use std::time::Instant;

/// Rule 13, Busy peer: the peer came back, so fire the connection's next timer now. After
/// an outage that is its backed-off PTO, whose probes pass the congestion window (RFC 9002,
/// section 6.2.4), so a busy sender resumes at once. Twice, as the keep-alive often comes
/// first: it only queues a PING, as the poke did. Only timers before `last_rx +
/// SURVIVE_OUTAGE` fire: the idle timer is never earlier, so a warp never ends a connection.
///
/// TODO: quinn-proto does not say which timer is next. Another one (an ACK delay, the
/// pacer) may fire instead, and the PTO then waits as before. Or the PTO fires twice:
/// 4 probes, not 2. After a ping blip with no QUIC outage, a pending loss-time timer may
/// declare packets lost early and halve the window once.
///
/// TODO: after an outage of over 60 s (70 s in the harness) the backed-off PTO lies past
/// the idle timer, so nothing warps; the idle peer's connection then times out, and the
/// link redials (S5).
fn warp(q: &mut quinn_proto::Connection, last_rx: Instant) {
    let until = last_rx + SURVIVE_OUTAGE;
    for _ in 0..2 {
        if let Some(t) = q.poll_timeout()
            && t < until
        {
            q.handle_timeout(t);
        }
    }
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
            // Raw peer control on a direct path, only from a known QUIC source, also in
            // direct-only mode: never a reflector (13-path-control.md, rules 3 and 6).
            Datagram::Peer if self.known_source(from) => {
                self.core(
                    at,
                    Event::Recv {
                        from,
                        bytes: &bytes,
                    },
                );
            }
            Datagram::Peer | Datagram::Unknown => {}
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

    /// `Tick` when `NetCore`'s deadline is due (10-netcore.md, rule 12).
    pub(super) fn core_tick(&mut self, at: Instant) {
        let now = at.saturating_duration_since(self.epoch);
        if self.netcore.deadline().is_some_and(|d| d <= now) {
            self.core(at, Event::Tick);
        }
    }

    /// A UDP send failed: loss for quinn-proto, an event for `NetCore` (rule 7).
    pub(super) fn send_failed(&mut self, at: Instant, to: SocketAddr, kind: std::io::ErrorKind) {
        tracing::debug!(%to, ?kind, "send failed: treated as loss");
        let kind = FailKind::of(kind);
        self.core(at, Event::SendFailed { to, kind });
    }

    /// Rules 12–13: the health, route and poke of every connection to the peer.
    fn status(&mut self, s: Status) {
        for c in self.conns.values_mut() {
            if c.peer != Some(s.peer) {
                continue;
            }
            let Some((_, q)) = &mut c.quinn else {
                continue;
            };
            if s.poke && c.established {
                q.ping();
                if s.healthy
                    && !c.healthy
                    && let Some(last_rx) = c.last_rx
                {
                    warp(q, last_rx);
                }
            }
            c.healthy = s.healthy;
            c.rtt = s.rtt;
            if c.established {
                c.publish(&mut self.out);
            }
        }
        tracing::trace!(peer = ?s.peer, via = %s.via, rtt = ?s.rtt, healthy = s.healthy, poke = s.poke, "link status");
    }

    /// The next transmit of `key`: direct as is, to a virtual address wrapped in `SEND`
    /// on the peer's current path (rule 10). A transmit with no route is dropped;
    /// quinn-proto retransmits it.
    pub(super) fn transmit_of(&mut self, key: ConnKey, at: Instant) -> Option<Transmit> {
        let got = loop {
            let c = self.conns.get_mut(&key)?;
            let (_, conn) = c.quinn.as_mut()?;
            self.buf.clear();
            let Some(t) = conn.poll_transmit(at, 1, &mut self.buf) else {
                break None;
            };
            let bytes = self.buf.get(..t.size).unwrap_or_default();
            let Some(peer) = self.vaddrs.node_at(t.destination) else {
                break Some(Transmit {
                    to: t.destination,
                    bytes: bytes.to_vec(),
                });
            };
            let mut out = Vec::with_capacity(SEND_HEADER_LEN.saturating_add(bytes.len()));
            if let Some(to) = self.netcore.wrap_send(peer, bytes, &mut out) {
                break Some(Transmit { to, bytes: out });
            }
        };
        self.endpoint_events(key);
        got
    }
}
