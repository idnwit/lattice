#![doc = include_str!("../README.md")]

mod tokio_udp;
mod udp_loop;

pub use udp_loop::UdpRelayLoop;

use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use std::time::Duration;

use lattice_relay_proto::{
    RejectAllVerifier, RelayFrame, RelayPeerId, RelayServerEngine, RelayVerifier,
};

/// Generic relay-server wiring over raw datagram I/O.
#[derive(Debug)]
pub struct RelayServer<D, P, V = RejectAllVerifier, N = lattice_relay_proto::ZeroNonceFill> {
    io: D,
    engine: RelayServerEngine<P, V, N>,
}

impl<D, P, V, N> RelayServer<D, P, V, N>
where
    D: DatagramIo,
    P: RelayPeerId,
    V: RelayVerifier<P>,
    N: lattice_relay_proto::NonceFill,
{
    /// Creates relay wiring from a raw datagram link.
    #[must_use]
    pub const fn new(io: D, engine: RelayServerEngine<P, V, N>) -> Self {
        Self { io, engine }
    }

    /// Datagram link the server reads and writes.
    #[must_use]
    pub(crate) const fn io(&self) -> &D {
        &self.io
    }

    /// Relay server engine.
    #[must_use]
    pub const fn engine(&self) -> &RelayServerEngine<P, V, N> {
        &self.engine
    }

    /// Mutable relay server engine, for explicit disconnect/ejection policy.
    #[must_use]
    pub const fn engine_mut(&mut self) -> &mut RelayServerEngine<P, V, N> {
        &mut self.engine
    }

    /// Moves all currently available datagrams through the relay engine at `now`.
    ///
    /// The caller owns the monotonic clock; the same input drives registration
    /// and challenge expiry. Unbounded: `UdpRelayLoop` pumps in bounded batches instead.
    pub fn pump(&mut self, now: Duration) -> Result<usize, LinkIoError> {
        self.pump_batch(now, usize::MAX).map(|batch| batch.sent())
    }

    /// Moves at most `max_datagrams` available datagrams through the engine at `now`, so a
    /// flood cannot hold the caller: it returns to its own events and a fresh clock.
    pub(crate) fn pump_batch(
        &mut self,
        now: Duration,
        max_datagrams: usize,
    ) -> Result<PumpBatch, LinkIoError> {
        let mut sent: usize = 0;
        for _ in 0..max_datagrams {
            let Some(event) = self.io.try_recv()? else {
                return Ok(PumpBatch {
                    sent,
                    drained: true,
                });
            };
            let DatagramEvent::Datagram { from, bytes } = event else {
                continue;
            };
            let frame = match RelayFrame::<P>::decode(&bytes) {
                Ok(frame) => frame,
                Err(error) => {
                    // Never the payload bytes (LG-15): source, length, and class only.
                    tracing::debug!(%from, len = bytes.len(), code = error.code(), "relay datagram dropped");
                    continue;
                }
            };
            for action in self.engine.handle_at(from, frame, now) {
                let transmit = Transmit::new(action.to(), action.bytes().clone());
                match self.io.try_send(&transmit)? {
                    SendOutcome::Sent => sent = sent.saturating_add(1),
                    // A full nonblocking socket is ordinary UDP loss for the
                    // relay engine; only real send-side I/O errors propagate.
                    SendOutcome::WouldBlock => {}
                }
            }
        }
        Ok(PumpBatch {
            sent,
            drained: false,
        })
    }
}

/// What one [`RelayServer::pump_batch`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PumpBatch {
    sent: usize,
    drained: bool,
}

impl PumpBatch {
    /// Engine replies accepted by the link as sent.
    #[must_use]
    pub(crate) const fn sent(self) -> usize {
        self.sent
    }

    /// Whether the link ran out of datagrams; `false` means the batch bound stopped it.
    #[must_use]
    pub(crate) const fn drained(self) -> bool {
        self.drained
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    struct FakeIo {
        inbound: VecDeque<DatagramEvent>,
        send: Result<SendOutcome, LinkIoError>,
    }

    impl FakeIo {
        fn one_hello(send: Result<SendOutcome, LinkIoError>) -> Self {
            let frame = RelayFrame::<[u8; 32]>::ConnectHello { peer: [1; 32] }.encode();
            Self {
                inbound: VecDeque::from([DatagramEvent::Datagram {
                    from: addr(9_001),
                    bytes: frame,
                }]),
                send,
            }
        }
    }

    impl DatagramIo for FakeIo {
        fn local_addr(&self) -> SocketAddr {
            addr(9_000)
        }

        fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError> {
            Ok(self.inbound.pop_front())
        }

        fn try_send(&mut self, _transmit: &Transmit) -> Result<SendOutcome, LinkIoError> {
            self.send.clone()
        }
    }

    fn server_with(send: Result<SendOutcome, LinkIoError>) -> RelayServer<FakeIo, [u8; 32]> {
        RelayServer::new(
            FakeIo::one_hello(send),
            RelayServerEngine::<[u8; 32]>::new(),
        )
    }

    #[test]
    fn local_mock_closure_composes_through_the_blanket_impl() {
        // Wiring mock, not authentication: a local accept-all closure that
        // performs no signature check. Production composition installs
        // `lattice-link-crypto`'s `relay_proof_decision`.
        let accept_all =
            |_: &[u8; 32], _: &[u8; 32], _: &[u8; 64]| lattice_relay_proto::VerifyDecision::Accept;
        let io = FakeIo::one_hello(Ok(SendOutcome::Sent));
        let engine = lattice_relay_proto::RelayServerEngine::with_verifier(
            lattice_relay_proto::RelayServerConfig::default(),
            accept_all,
            lattice_relay_proto::ZeroNonceFill,
        );
        let mut server = RelayServer::new(io, engine);
        assert_eq!(server.pump(Duration::ZERO), Ok(1), "case=challenge_sent");
    }

    #[test]
    fn send_error_is_propagated_but_wouldblock_is_udp_loss() {
        let mut failing = server_with(Err(LinkIoError::Closed));
        assert_eq!(
            failing.pump(Duration::ZERO),
            Err(LinkIoError::Closed),
            "case=send_error_propagates"
        );

        let mut full = server_with(Ok(SendOutcome::WouldBlock));
        assert_eq!(full.pump(Duration::ZERO), Ok(0), "case=wouldblock_is_loss");
    }

    #[test]
    fn a_batch_stops_at_its_bound_and_leaves_the_rest_queued() {
        let mut io = FakeIo::one_hello(Ok(SendOutcome::Sent));
        let hello = io.inbound[0].clone();
        io.inbound = std::iter::repeat_n(hello, 5).collect();
        let mut server = RelayServer::new(io, RelayServerEngine::<[u8; 32]>::new());
        let batch = server.pump_batch(Duration::ZERO, 2).unwrap();
        assert!(!batch.drained(), "case=bounded");
        assert_eq!(server.io().inbound.len(), 3, "case=rest_queued");
        let rest = server.pump_batch(Duration::ZERO, 8).unwrap();
        assert!(rest.drained(), "case=drained");
    }
}
