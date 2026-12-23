//! The relay event loop over one UDP socket (RB-11 to RB-13).

use crate::RelayServer;
use crate::snapshot::{SnapshotQueue, SnapshotReply, SnapshotRequests};
use crate::tokio_udp::TokioUdp;
use lattice_link_contract::{DatagramIo as _, LinkIoError};
use lattice_relay_proto::{NonceMac, RelayPeerId, RelayServerEngine, RelayVerifier};
use std::net::SocketAddr;
use tokio::time::Instant;

/// Most datagrams one loop turn handles before it checks shutdown and refreshes its clock, so a
/// flood never hides a stop signal (RB-15) or freezes expiry (RB-11). 64 keeps a turn short
/// while amortizing the readiness check.
pub(crate) const MAX_DATAGRAMS_PER_TURN: usize = 64;

/// The relay serving one UDP socket: it sleeps until a datagram arrives or the engine's
/// earliest expiry is due, never on a fixed tick.
#[derive(Debug)]
pub struct UdpRelayLoop<P, V, M> {
    server: RelayServer<TokioUdp, P, V, M>,
    epoch: Instant,
    wakeups: u64,
    snapshots: SnapshotQueue<P>,
}

impl<P, V, M> UdpRelayLoop<P, V, M>
where
    P: RelayPeerId,
    V: RelayVerifier<P>,
    M: NonceMac,
{
    /// Binds `listen` and wraps `engine`. Must run inside a tokio runtime with I/O and time
    /// enabled; the loop's monotonic clock starts here.
    pub async fn bind(
        listen: SocketAddr,
        engine: RelayServerEngine<P, V, M>,
    ) -> std::io::Result<Self> {
        let io = TokioUdp::bind(listen).await?;
        Ok(Self {
            server: RelayServer::new(io, engine),
            epoch: Instant::now(),
            wakeups: 0,
            snapshots: SnapshotQueue::new(),
        })
    }

    /// The bound socket address.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.server.io().local_addr()
    }

    /// The relay engine, for counts and inspection.
    #[must_use]
    pub const fn engine(&self) -> &RelayServerEngine<P, V, M> {
        self.server.engine()
    }

    /// A handle that asks this loop for snapshots while it runs (RB-28).
    #[must_use]
    pub fn snapshot_requests(&self) -> SnapshotRequests<P> {
        self.snapshots.requests()
    }

    /// How many times the loop woke for a datagram or a due expiry; an idle relay stays at zero.
    #[must_use]
    pub const fn wakeups(&self) -> u64 {
        self.wakeups
    }

    /// Serves until `shutdown` completes (`Ok`) or the socket fails (`Err`).
    ///
    /// Each turn blocks on the first of: `shutdown`, socket readiness, or the engine's
    /// earliest registration or client expiry (RB-11). No deadline and no datagram means
    /// no wakeup at all (RB-12). A malformed or refused datagram is dropped by the pump and
    /// never ends the loop (RB-13). A turn handles at most `MAX_DATAGRAMS_PER_TURN` (64) datagrams.
    pub async fn run(&mut self, shutdown: impl Future<Output = ()>) -> Result<(), LinkIoError> {
        let mut shutdown = std::pin::pin!(shutdown);
        loop {
            let due = self
                .server
                .engine()
                .next_deadline()
                .and_then(|deadline| self.epoch.checked_add(deadline));
            let wake = tokio::select! {
                biased;
                () = &mut shutdown => return Ok(()),
                ready = self.server.io().socket().readable() => Wake::Readable(ready),
                () = sleep_until(due) => Wake::Due,
                reply = self.snapshots.next() => Wake::Snapshot(reply),
            };
            self.wakeups = self.wakeups.saturating_add(1);
            let now = self.epoch.elapsed();
            if let Wake::Snapshot(reply) = wake {
                self.server.engine_mut().expire(now);
                // Err: the asker is gone, so nobody needs the answer.
                let _unused = reply.send(self.server.engine().snapshot());
                continue;
            }
            if let Wake::Readable(ready) = wake {
                ready.map_err(|error| LinkIoError::Io(error.kind().to_string()))?;
                let batch = self.server.pump_batch(now, MAX_DATAGRAMS_PER_TURN)?;
                if !batch.drained() {
                    // The socket stays readable, so `select!` alone would never yield: hand the
                    // thread back so the runtime drives timers and signals before the next turn.
                    tokio::task::yield_now().await;
                }
            }
            self.server.engine_mut().expire(now);
        }
    }
}

/// Why one loop turn woke.
enum Wake<P> {
    Readable(std::io::Result<()>),
    Due,
    Snapshot(SnapshotReply<P>),
}

/// Sleeps until `due`, or forever when nothing is due.
async fn sleep_until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}
