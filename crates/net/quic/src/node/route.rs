//! Datagrams in and out through `LinkCore` (12-node.md, rules 8–13; 15-link.md,
//! rules 15–19).
//!
//! In: every datagram goes to the link; QUIC from a link peer comes back as from its
//! `PeerAddr`. Out: a transmit to a `PeerAddr` is wrapped by `LinkCore::send` on the
//! peer's current path. The link's outputs are carried out after each input.

use super::{CallId, ConnKey, Node, Output, Transmit, Value};
use crate::tls::SURVIVE_OUTAGE;
use bytes::BytesMut;
use lattice_link::{FailKind, LinkOutput, PeerAddr};
use lattice_transport::LinkStatus;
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
    /// One datagram read: the link takes it, and QUIC from a link peer reaches
    /// quinn-proto from the peer's `PeerAddr` (15-link.md, rule 16).
    pub(super) fn datagram(&mut self, at: Instant, from: SocketAddr, mut bytes: BytesMut) {
        let now = at.saturating_duration_since(self.epoch);
        let input = lattice_link::Input::Datagram {
            from,
            bytes: &bytes,
        };
        let Some(d) = self.link.handle(now, self.wall_ms, input) else {
            return;
        };
        let range = d.range();
        let mut quic = bytes.split_off(range.start);
        quic.truncate(range.len());
        self.quic(at, d.peer(), quic);
    }

    /// Feeds one input other than a datagram to the link.
    pub(super) fn link_input(&mut self, at: Instant, input: lattice_link::Input<'_>) {
        let now = at.saturating_duration_since(self.epoch);
        // Only a datagram delivers QUIC.
        let _none = self.link.handle(now, self.wall_ms, input);
    }

    /// A UDP send failed: loss for quinn-proto, an input for the link (rule 7).
    pub(super) fn send_failed(&mut self, at: Instant, to: SocketAddr, kind: std::io::ErrorKind) {
        tracing::debug!(%to, ?kind, "send failed: treated as loss");
        let kind = FailKind::of(kind);
        self.link_input(at, lattice_link::Input::SendFailed { to, kind });
    }

    /// Carries out the link's outputs in order: statuses, sessions for `connect`, handle
    /// replies, relay statuses.
    pub(super) fn link_outputs(&mut self, at: Instant) {
        while let Some(out) = self.link.poll_output() {
            match out {
                LinkOutput::Status { peer, status, poke } => self.status(peer, status, poke),
                LinkOutput::Session { call, result } => {
                    let Some((id, node)) = self.sessions.remove(&call) else {
                        continue;
                    };
                    match result {
                        Ok(peer) => self.open(at, id, node, peer),
                        Err(e) => self.out.push(Output::Reply {
                            id,
                            value: Value::Conn(Err(e)),
                        }),
                    }
                }
                LinkOutput::Reply { call, reply } => {
                    if let Some(id) = self.link_calls.remove(&call) {
                        self.out.push(Output::Reply {
                            id,
                            value: Value::Link(reply),
                        });
                    }
                }
                LinkOutput::Relays(all) => self.out.push(Output::Relays(all)),
            }
        }
    }

    /// The link's ticket for the command `id`: unique, as command ids are.
    pub(super) fn ticket(id: CallId) -> lattice_link::CallId {
        lattice_link::CallId::new(id.0)
    }

    /// Rules 12–13: the health, path and poke of every connection to `peer`.
    fn status(&mut self, peer: PeerAddr, status: LinkStatus, poke: bool) {
        for c in self.conns.values_mut() {
            if c.peer_addr != Some(peer) {
                continue;
            }
            let Some((_, q)) = &mut c.quinn else {
                continue;
            };
            if poke && c.established {
                q.ping();
                if status.healthy()
                    && !c.healthy
                    && let Some(last_rx) = c.last_rx
                {
                    warp(q, last_rx);
                }
            }
            c.seed_link(&status);
            if c.established {
                c.publish(&mut self.out);
            }
        }
        tracing::trace!(?peer, ?status, poke, "link status");
    }

    /// The next transmit of `key`, wrapped by the link for its peer (rule 10). A transmit
    /// the link cannot send now is dropped; quinn-proto retransmits it.
    pub(super) fn transmit_of(&mut self, key: ConnKey, at: Instant) -> Option<Transmit> {
        let now = at.saturating_duration_since(self.epoch);
        let got = loop {
            let c = self.conns.get_mut(&key)?;
            let (_, conn) = c.quinn.as_mut()?;
            self.buf.clear();
            let Some(t) = conn.poll_transmit(at, 1, &mut self.buf) else {
                break None;
            };
            let bytes = self.buf.get(..t.size).unwrap_or_default();
            let Some(peer) = PeerAddr::of(t.destination) else {
                continue;
            };
            if let Some(t) = self.link.send(now, peer, bytes) {
                break Some(Transmit {
                    to: t.to(),
                    bytes: t.bytes().to_vec(),
                });
            }
        };
        self.endpoint_events(key);
        got
    }
}
