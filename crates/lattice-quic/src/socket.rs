//! The magic socket: one UDP socket, many paths (01-transport.md, Paths).
//!
//! M2.3 carries the relay path only. Direct paths, probes and duplicate sending
//! land with hole punching (ROADMAP M2.5). M2.8 adds several registrations on the one
//! socket: the home relay plus each dialed peer's relay (D49).

mod relays;
mod vaddr;
mod wait;

use crate::tls;
use lattice_key::{NodeId, NodeKey};
use lattice_relay_proto::{ClientEvent, Datagram, SEND_HEADER_LEN, classify};
use lattice_transport::{HomeRelay, PathKind, RelayStatus};
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, UdpPoller};
use relays::Relays;
pub(crate) use relays::same_endpoint;
use std::fmt;
use std::future::Future;
use std::io::{self, IoSliceMut};
use std::net::SocketAddr;
use std::ops::Range;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::ReadBuf;
use tokio::sync::{Notify, watch};
use vaddr::VirtualAddrs;

/// Datagrams dropped in one `poll_recv` before it yields to other tasks, so junk on the
/// socket cannot starve the runtime (01-transport.md, Paths rule 10; proposed).
const RECV_BUDGET: usize = 64;

/// Registrar wake-up when every client stopped on a relay id error: nothing is due, but a
/// relay change or a dial wakes it at once.
const IDLE_WAIT: Duration = Duration::from_secs(3600);

/// `AsyncUdpSocket` that hides relay vs direct from quinn.
///
/// - Outgoing: virtual peer address → NodeId → `SEND` through the relay that carries the
///   peer, else the home relay (Paths rule 2; Connect sequence step 6).
/// - Incoming: demux by first byte; `RECV` is handed to quinn as coming from the
///   peer's virtual address (rule 3). Anything else is dropped (rule 10).
/// - Registrations and keepalives run in a task beside it (rule 4). The home
///   registration never stops, until a relay id error.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
)]
#[derive(Debug)]
pub(crate) struct MagicSocket {
    udp: tokio::net::UdpSocket,
    /// The socket is IPv6: quinn then sees every peer as v4-mapped (quinn `ensure_ipv6`).
    v6: bool,
    start: Instant,
    relays: Mutex<Relays>,
    vaddrs: Mutex<VirtualAddrs>,
    /// The home registration, for the host (pin, status). Never sent while a waiter
    /// could hold `relays`.
    home: watch::Sender<RelayStatus>,
    /// Bumped on every registration change; dials wait on it.
    changes: watch::Sender<()>,
    /// Wakes the registrar early (NAT rebinding, `COOKIE`, a new registration: register now).
    wake: Arc<Notify>,
}

impl MagicSocket {
    /// Wraps a bound UDP socket that registers with `relay`.
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
    )]
    pub(crate) fn new(udp: tokio::net::UdpSocket, relay: HomeRelay) -> Self {
        let v6 = udp.local_addr().is_ok_and(|a| a.is_ipv6());
        let relays = Relays::new(relay);
        Self {
            udp,
            v6,
            start: Instant::now(),
            home: watch::Sender::new(relays.home_status()),
            relays: Mutex::new(relays),
            vaddrs: Mutex::new(VirtualAddrs::default()),
            changes: watch::Sender::new(()),
            wake: Arc::new(Notify::new()),
        }
    }

    /// Starts registration and keepalive. The task ends once the socket is dropped.
    pub(crate) fn spawn_registrar(self: &Arc<Self>, key: Arc<NodeKey>) {
        let sock = Arc::downgrade(self);
        let wake = self.wake.clone();
        tokio::spawn(registrar(sock, wake, key));
    }

    /// Moves the home registration to `relay` (specs/10-settings.md, rule 35): a fresh
    /// `RelayClient` registers there at once. Datagrams from the old relay are dropped from
    /// now on; its binding expires on its own (01-transport.md, Relay rule 9). The same
    /// relay with the id already in use changes nothing (the pin just written, rule 39).
    pub(crate) fn set_home_relay(&self, relay: HomeRelay) {
        if !lock(&self.relays).set_home(relay) {
            return;
        }
        self.publish();
        self.wake.notify_one();
    }

    /// The home relay's address.
    pub(crate) fn home_addr(&self) -> SocketAddr {
        lock(&self.relays).home_addr()
    }

    /// The home registration's status, updated on each change.
    pub(crate) fn home_status(&self) -> watch::Receiver<RelayStatus> {
        self.home.subscribe()
    }

    /// Every registration's status, the home relay first.
    pub(crate) fn relay_statuses(&self) -> Vec<RelayStatus> {
        lock(&self.relays).statuses()
    }

    /// The address quinn knows `peer` by, in the socket's family. `None` when no
    /// address is free (Paths rule 9).
    pub(crate) fn virtual_addr(&self, peer: NodeId) -> Option<SocketAddr> {
        let addr = lock(&self.vaddrs).addr_of(peer)?;
        Some(match addr {
            SocketAddr::V4(a) if self.v6 => {
                SocketAddr::new(std::net::IpAddr::V6(a.ip().to_ipv6_mapped()), a.port())
            }
            other => other,
        })
    }

    /// The path packets to `peer` take now. Relay only until hole punching (M2.5).
    pub(crate) fn path_of(&self, _peer: NodeId) -> PathKind {
        PathKind::Relay
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    /// Tells waiters and the host that a registration changed.
    fn publish(&self) {
        let status = lock(&self.relays).home_status();
        self.home.send_if_modified(|now| {
            let changed = *now != status;
            *now = status;
            changed
        });
        self.changes.send_replace(());
    }

    /// Sends due `REGISTER`s and `KEEPALIVE`s. Returns when the registrar must run again.
    async fn drive_relays(&self, key: &NodeKey) -> Duration {
        let now = self.now();
        let mut sends = Vec::new();
        let next = lock(&self.relays).drive(now, key, tls::random_nonce, unix_secs(), &mut sends);
        self.publish();
        for (relay, bytes) in sends {
            if let Err(e) = self.udp.send_to(&bytes, relay).await {
                // UDP is best effort: the next deadline retries.
                tracing::debug!(error = %e, %relay, "relay send failed");
            }
        }
        next.unwrap_or(now.saturating_add(IDLE_WAIT))
    }

    /// What quinn sees of one received datagram: the virtual source and the packet range.
    fn demux(&self, src: SocketAddr, bytes: &[u8]) -> Option<(SocketAddr, Range<usize>)> {
        if classify(bytes) != Datagram::Relay {
            // Direct QUIC needs a validated path (M2.5). Rule 10: drop.
            return None;
        }
        let event = lock(&self.relays).on_datagram(self.now(), src, bytes)?;
        match event {
            ClientEvent::Packet { src, packet } => return Some((self.virtual_addr(src)?, packet)),
            ClientEvent::Registered { observed } => {
                tracing::debug!(relay = %src, observed = %observed.addr(), "relay registered");
            }
            ClientEvent::AddrChanged { observed } => {
                // The token stays until the new REG_OK (Relay rule 16).
                tracing::debug!(relay = %src, observed = %observed.addr(), "nat rebinding: re-registering");
                self.wake.notify_one();
            }
            ClientEvent::RegisterDue => {
                // COOKIE (Relay rules 22 and 28): the registrar sends the next REGISTER now.
                self.wake.notify_one();
            }
            ClientEvent::IdLearned { relay_id } => {
                // First contact pinned the id (Relay rule 26); the host persists it.
                tracing::info!(relay = %src, %relay_id, "relay id pinned on first contact");
                self.wake.notify_one();
            }
            ClientEvent::Stopped(e) => {
                tracing::debug!(relay = %src, error = ?e, "relay registration stopped");
            }
            // Hole punching lands in M2.5.
            ClientEvent::PunchGo { .. } => return None,
        }
        self.publish();
        None
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
)]
async fn registrar(sock: Weak<MagicSocket>, wake: Arc<Notify>, key: Arc<NodeKey>) {
    loop {
        let (start, next) = {
            let Some(s) = sock.upgrade() else { return };
            (s.start, s.drive_relays(&key).await)
        };
        // The socket is not held while sleeping, so dropping the endpoint ends this task.
        let at = tokio::time::Instant::from_std(start + next);
        tokio::select! {
            () = tokio::time::sleep_until(at) => {}
            () = wake.notified() => {}
        }
    }
}

impl AsyncUdpSocket for MagicSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(Writable {
            sock: self,
            fut: None,
        })
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        let Some(peer) = lock(&self.vaddrs).node_at(transmit.destination) else {
            // Not a peer address: nothing can carry it. Drop, like a lost datagram.
            return Ok(());
        };
        let mut out = Vec::with_capacity(SEND_HEADER_LEN.saturating_add(transmit.contents.len()));
        let Some(relay_addr) = lock(&self.relays).wrap_send(peer, transmit.contents, &mut out)
        else {
            // Not registered yet: quinn retransmits once the registration holds.
            return Ok(());
        };
        send_outcome(self.udp.try_send_to(&out, relay_addr), relay_addr)
    }

    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let (Some(buf), Some(m)) = (bufs.first_mut(), meta.first_mut()) else {
            return Poll::Ready(Ok(0));
        };
        for _ in 0..RECV_BUDGET {
            let mut rb = ReadBuf::new(buf);
            let src = ready!(self.udp.poll_recv_from(cx, &mut rb))?;
            let len = rb.filled().len();
            let Some((from, packet)) = buf.get(..len).and_then(|b| self.demux(src, b)) else {
                continue;
            };
            let n = packet.len();
            buf.copy_within(packet, 0);
            *m = RecvMeta {
                addr: from,
                len: n,
                stride: n,
                ecn: None,
                dst_ip: None,
            };
            return Poll::Ready(Ok(1));
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.udp.local_addr()
    }
}

type WritableFut = Pin<Box<dyn Future<Output = io::Result<()>> + Send + Sync>>;

/// Write readiness for one quinn task (same pattern as quinn's tokio runtime).
struct Writable {
    sock: Arc<MagicSocket>,
    fut: Option<WritableFut>,
}

impl fmt::Debug for Writable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Writable").finish_non_exhaustive()
    }
}

impl UdpPoller for Writable {
    fn poll_writable(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let fut = this.fut.get_or_insert_with(|| {
            let sock = this.sock.clone();
            Box::pin(async move { sock.udp.writable().await })
        });
        let res = fut.as_mut().poll(cx);
        if res.is_ready() {
            this.fut = None;
        }
        res
    }
}

/// Wall clock for `REGISTER.ts` (01, Relay wire format). Before 1970: 0, so the relay
/// refuses it as stale (fail closed).
pub(crate) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Locks `m`. Poisoning is ignored: every critical section is a short, panic-free call.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.14(c) (architecture.md, Lock exceptions)"
)]
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What quinn hears of one UDP send (12-node.md rule 5; bug FR1). A send
/// error is packet loss: quinn's connection driver ends on any error but `WouldBlock`, so
/// only that one reaches it (quinn then waits for writability).
fn send_outcome(sent: io::Result<usize>, to: SocketAddr) -> io::Result<()> {
    match sent {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(e),
        Err(e) => {
            // Lost like any datagram; quinn retransmits. Never end the connection on it.
            tracing::debug!(error = %e, relay = %to, "udp send failed: packet lost");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FR1: quinn's connection driver ends on any error `try_send` returns (quinn 0.11.12,
    /// `connection.rs:1061`, `:266`). Only `WouldBlock` may reach it: quinn then waits for
    /// writability. Every other error is a lost datagram.
    #[test]
    fn a_send_error_is_packet_loss() {
        use io::ErrorKind as K;
        let to: SocketAddr = "192.0.2.1:3478".parse().expect("literal address");
        let lost = [
            K::NetworkUnreachable,
            K::HostUnreachable,
            K::AddrNotAvailable,
            K::NetworkDown,
            K::ConnectionRefused,
            K::PermissionDenied,
            K::OutOfMemory,
            K::Other,
        ];
        for kind in lost {
            let got = send_outcome(Err(io::Error::from(kind)), to);
            assert!(
                got.is_ok(),
                "case={kind:?}: a send error must be packet loss, got {got:?}"
            );
        }
        let full = send_outcome(Err(io::Error::from(K::WouldBlock)), to);
        assert_eq!(
            full.map_err(|e| e.kind()),
            Err(K::WouldBlock),
            "case=WouldBlock"
        );
        assert!(send_outcome(Ok(1200), to).is_ok(), "case=sent");
    }
}
