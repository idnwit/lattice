//! Relays for tests (15-link.md › Harness): [`MemRelay`], an in-process `RelayEngine` for
//! sans-IO pipes, and [`UdpRelay`], the same engine on a UDP socket, as `lattice-relay`
//! drives it.

use super::key;
use crate::core::relay::HomeRelay;
use lattice_key::NodeId;
use lattice_relay_proto::{DEFAULT_TTL, EngineOutput, Now, RelayEngine, SEND_HEADER_LEN, Token};
use std::net::SocketAddr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Largest datagram a relay takes: a 1200-byte QUIC payload in a `SEND` (01-transport.md,
/// Paths rule 7).
const MAX_DATAGRAM: usize = 1_200 + SEND_HEADER_LEN;

/// An in-process relay with the key of `seed`.
pub struct MemRelay {
    engine: RelayEngine,
    addr: SocketAddr,
    seed: u8,
    tokens: u64,
}

impl MemRelay {
    /// A relay at `addr` with the key of `seed`.
    pub fn new(addr: SocketAddr, seed: u8) -> Self {
        Self {
            engine: RelayEngine::new(key(seed).node_id(), DEFAULT_TTL, [seed; 32]),
            addr,
            seed,
            tokens: 0,
        }
    }

    /// Its address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Its relay id.
    pub(super) fn id(&self) -> NodeId {
        key(self.seed).node_id()
    }

    /// Its home relay config, pinned.
    pub fn home(&self) -> HomeRelay {
        HomeRelay::new(self.addr, self.id())
    }

    /// A process restart: every registration and token is forgotten (S8).
    pub fn restart(&mut self) {
        let secret = [self.seed.wrapping_add(1); 32];
        self.engine = RelayEngine::new(self.id(), DEFAULT_TTL, secret);
    }

    /// Handles one datagram at `now`, wall clock `unix_secs`: its answer or forward, if any.
    pub fn handle(
        &mut self,
        now: Duration,
        unix_secs: u64,
        from: SocketAddr,
        bytes: &[u8],
    ) -> Option<(SocketAddr, Vec<u8>)> {
        self.tokens = self.tokens.wrapping_add(1);
        let token = Token::from_bytes(self.tokens.to_be_bytes());
        let now = Now::new(now, unix_secs);
        self.engine.on_tick(now);
        match self.engine.handle(now, from, bytes, token) {
            EngineOutput::Drop => None,
            EngineOutput::Reply(t) | EngineOutput::Forward(t) => {
                Some((t.dst(), t.bytes().to_vec()))
            }
        }
    }
}

/// A relay on a UDP socket, run by a tokio task until the runtime ends.
#[derive(Debug, Clone, Copy)]
pub struct UdpRelay {
    home: HomeRelay,
}

impl UdpRelay {
    /// Binds `bind` and relays there with the key of `seed`. Panics in the task on a
    /// datagram over `MAX_DATAGRAM`: a test that sends one fails.
    ///
    /// # Errors
    ///
    /// The bind error.
    pub async fn spawn(bind: SocketAddr, seed: u8) -> std::io::Result<Self> {
        let sock = tokio::net::UdpSocket::bind(bind).await?;
        let addr = sock.local_addr()?;
        let mut relay = MemRelay::new(addr, seed);
        tokio::spawn(async move {
            let start = Instant::now();
            let mut buf = vec![0; 2048];
            while let Ok((n, src)) = sock.recv_from(&mut buf).await {
                assert!(n <= MAX_DATAGRAM, "datagram of {n} bytes to the relay");
                let unix = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let bytes = buf.get(..n).unwrap_or_default();
                if let Some((to, out)) = relay.handle(start.elapsed(), unix, src, bytes) {
                    drop(sock.send_to(&out, to).await);
                }
            }
        });
        Ok(Self {
            home: HomeRelay::new(addr, key(seed).node_id()),
        })
    }

    /// Its home relay config, pinned.
    pub fn home(&self) -> HomeRelay {
        self.home
    }

    /// Its address.
    pub fn addr(&self) -> SocketAddr {
        self.home.addr()
    }
}
