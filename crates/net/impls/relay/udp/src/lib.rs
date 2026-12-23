#![doc = include_str!("../README.md")]

mod snapshot;
mod tokio_udp;
mod udp_loop;

pub use snapshot::SnapshotRequests;
pub use udp_loop::UdpRelayLoop;

use lattice_link_contract::{DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit};
use std::time::Duration;

use lattice_relay_proto::{
    NonceMac, RelayFrame, RelayPeerId, RelayServerEngine, RelayServerOutput, RelayVerifier,
};

/// Generic relay-server wiring over raw datagram I/O.
#[derive(Debug)]
pub struct RelayServer<D, P, V, M> {
    io: D,
    engine: RelayServerEngine<P, V, M>,
}

impl<D, P, V, M> RelayServer<D, P, V, M>
where
    D: DatagramIo,
    P: RelayPeerId,
    V: RelayVerifier<P>,
    M: NonceMac,
{
    /// Creates relay wiring from a raw datagram link.
    #[must_use]
    pub const fn new(io: D, engine: RelayServerEngine<P, V, M>) -> Self {
        Self { io, engine }
    }

    /// Datagram link the server reads and writes.
    #[must_use]
    pub(crate) const fn io(&self) -> &D {
        &self.io
    }

    /// Relay server engine.
    #[must_use]
    pub const fn engine(&self) -> &RelayServerEngine<P, V, M> {
        &self.engine
    }

    /// Mutable relay server engine, for expiry.
    #[must_use]
    pub(crate) const fn engine_mut(&mut self) -> &mut RelayServerEngine<P, V, M> {
        &mut self.engine
    }

    /// Moves all currently available datagrams through the relay engine at `now`.
    ///
    /// The caller owns the monotonic clock; the same input drives registration
    /// and client expiry. Unbounded: `UdpRelayLoop` pumps in bounded batches instead.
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
            let out = self.engine.handle_at(from, frame, now);
            sent = sent.saturating_add(self.perform(from, &out)?);
        }
        Ok(PumpBatch {
            sent,
            drained: false,
        })
    }

    /// Sends the engine's datagram, if any, and logs a refusal (RB-8, RB-18).
    fn perform(
        &mut self,
        from: std::net::SocketAddr,
        out: &RelayServerOutput,
    ) -> Result<usize, LinkIoError> {
        if let Some(refused) = out.refused() {
            tracing::debug!(%from, code = refused.code(), "relay registration refused");
        }
        let Some(action) = out.transmit() else {
            return Ok(0);
        };
        let transmit = Transmit::new(action.to(), action.bytes().clone());
        match self.io.try_send(&transmit)? {
            SendOutcome::Sent => Ok(1),
            // A full nonblocking socket is ordinary UDP loss for the relay
            // engine; only real send-side I/O errors propagate.
            SendOutcome::WouldBlock => Ok(0),
        }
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
    use lattice_relay_proto::{RelayServerConfig, VerifyDecision};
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
        fn one_register(send: Result<SendOutcome, LinkIoError>) -> Self {
            let frame = RelayFrame::<[u8; 32]>::Register {
                peer: [1; 32],
                nonce: [0; 32],
                signature: [0; 64],
            }
            .encode();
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

    type Verifier = fn(&[u8; 32], &[u8; 32], &[u8; 64]) -> VerifyDecision;
    type Mac = fn(&[u8]) -> [u8; 32];

    /// Wiring mock, not authentication.
    fn accept_all(_: &[u8; 32], _: &[u8; 32], _: &[u8; 64]) -> VerifyDecision {
        VerifyDecision::Accept
    }

    fn mac(_: &[u8]) -> [u8; 32] {
        [1; 32]
    }

    fn server(io: FakeIo) -> RelayServer<FakeIo, [u8; 32], Verifier, Mac> {
        let engine = RelayServerEngine::new(
            RelayServerConfig::default(),
            accept_all as Verifier,
            mac as Mac,
        );
        RelayServer::new(io, engine)
    }

    #[test]
    fn a_register_is_answered_with_a_challenge() {
        let mut server = server(FakeIo::one_register(Ok(SendOutcome::Sent)));
        assert_eq!(server.pump(Duration::ZERO), Ok(1), "case=challenge_sent");
    }

    #[test]
    fn send_error_is_propagated_but_wouldblock_is_udp_loss() {
        let mut failing = server(FakeIo::one_register(Err(LinkIoError::Closed)));
        assert_eq!(
            failing.pump(Duration::ZERO),
            Err(LinkIoError::Closed),
            "case=send_error_propagates"
        );

        let mut full = server(FakeIo::one_register(Ok(SendOutcome::WouldBlock)));
        assert_eq!(full.pump(Duration::ZERO), Ok(0), "case=wouldblock_is_loss");
    }

    #[test]
    fn a_batch_stops_at_its_bound_and_leaves_the_rest_queued() {
        let mut io = FakeIo::one_register(Ok(SendOutcome::Sent));
        let register = io.inbound[0].clone();
        io.inbound = std::iter::repeat_n(register, 5).collect();
        let mut server = server(io);
        let batch = server.pump_batch(Duration::ZERO, 2).unwrap();
        assert!(!batch.drained(), "case=bounded");
        assert_eq!(server.io().inbound.len(), 3, "case=rest_queued");
        let rest = server.pump_batch(Duration::ZERO, 8).unwrap();
        assert!(rest.drained(), "case=drained");
    }
}
