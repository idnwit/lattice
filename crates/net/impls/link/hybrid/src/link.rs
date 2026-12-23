use lattice_hybrid_engine::{HybridEngine, HybridInput, HybridOutput};
use lattice_link_contract::{
    DatagramEvent, DatagramIo, LinkError, LinkOutput, SendOutcome, Transmit,
};
use std::collections::VecDeque;

const MAX_PENDING_TRANSMITS: usize = 64;
const MAX_OUTPUTS: usize = 256;
/// Consecutive `try_recv` failures before a receive error is surfaced as
/// persistent: one transient failure may be a spurious wakeup artifact, but
/// a silent permanent break would wedge the link with no upward signal.
const RECV_ERROR_THRESHOLD: u32 = 3;

/// Generic wiring from raw datagram I/O plus [`HybridEngine`] to [`PeerLink`](lattice_link_contract::PeerLink).
#[derive(Debug)]
pub struct LinkHybrid<D: DatagramIo> {
    io: D,
    engine: HybridEngine,
    pending: VecDeque<Transmit>,
    outputs: VecDeque<LinkOutput>,
    /// Consecutive receive-side I/O failures, reset by any successful
    /// `try_recv` call.
    recv_errors: u32,
}

impl<D: DatagramIo> LinkHybrid<D> {
    /// Creates the wiring layer from its raw link and sans-IO engine.
    #[must_use]
    pub fn new(io: D, engine: HybridEngine) -> Self {
        Self {
            io,
            engine,
            pending: VecDeque::new(),
            outputs: VecDeque::new(),
            recv_errors: 0,
        }
    }

    /// Raw datagram I/O, for the single owner to wait on its readiness
    /// between pumps. Taking datagrams through it bypasses the engine.
    pub const fn io_mut(&mut self) -> &mut D {
        &mut self.io
    }

    /// Sans-IO engine. Crate-internal: the `PeerLink` adapter is the only
    /// consumer; owners interact through the contract surface alone.
    #[must_use]
    pub(crate) const fn engine(&self) -> &HybridEngine {
        &self.engine
    }

    /// Mutable sans-IO engine, crate-internal for the `PeerLink` adapter.
    pub(crate) const fn engine_mut(&mut self) -> &mut HybridEngine {
        &mut self.engine
    }

    pub(crate) fn pump(&mut self) -> Result<(), LinkError> {
        while let Some(transmit) = self.pending.pop_front() {
            match self.io.try_send(&transmit) {
                Ok(SendOutcome::Sent) => {}
                Ok(SendOutcome::WouldBlock) => {
                    self.pending.push_front(transmit);
                    break;
                }
                Err(_) => return Err(LinkError::Io),
            }
        }

        self.drain_io();

        while let Some(output) = self.engine.poll_output() {
            match output {
                HybridOutput::Transmit(transmit) => self.send_transmit(transmit)?,
                HybridOutput::Datagram { peer, bytes } => {
                    self.push_output(LinkOutput::Datagram { peer, bytes });
                }
                HybridOutput::Status { peer, state } => {
                    self.push_output(LinkOutput::Status { peer, state });
                }
                HybridOutput::Paired { peer, name } => {
                    self.push_output(LinkOutput::Paired { peer, name });
                }
                HybridOutput::Proved { peer } => {
                    self.push_output(LinkOutput::Proved { peer });
                }
            }
        }
        Ok(())
    }

    /// Drains raw datagram events into the engine. Writable notification
    /// means the queue may accept more bytes now; no input event is
    /// synthesized for it.
    fn drain_io(&mut self) {
        loop {
            let event = match self.io.try_recv() {
                Ok(Some(event)) => {
                    self.recv_errors = 0;
                    event
                }
                Ok(None) => {
                    self.recv_errors = 0;
                    break;
                }
                Err(_) => {
                    // A persistent receive failure is surfaced upward instead
                    // of silently breaking the drain loop: without the signal
                    // the link would stop receiving forever with no visible
                    // error. Transient isolated failures stay quiet; once the
                    // streak is persistent every further failure is reported.
                    self.recv_errors = self.recv_errors.saturating_add(1);
                    if self.recv_errors >= RECV_ERROR_THRESHOLD {
                        self.push_output(LinkOutput::Error {
                            error: LinkError::Io,
                        });
                    }
                    break;
                }
            };
            match event {
                DatagramEvent::Datagram { from, bytes } => {
                    self.engine.handle(HybridInput::Datagram { from, bytes });
                }
                DatagramEvent::SendFailed { to, kind } => {
                    self.engine.handle(HybridInput::SendFailed { to, kind });
                }
                DatagramEvent::Writable => {}
            }
        }
    }

    /// Pumps once, surfacing I/O failure as an out-of-band error output
    /// instead of failing the calling operation.
    pub(crate) fn pump_reporting(&mut self) {
        if let Err(error) = self.pump() {
            self.push_output(LinkOutput::Error { error });
        }
    }

    fn send_transmit(&mut self, transmit: Transmit) -> Result<(), LinkError> {
        match self.io.try_send(&transmit) {
            Ok(SendOutcome::Sent) => Ok(()),
            Ok(SendOutcome::WouldBlock) => {
                if self.pending.len() < MAX_PENDING_TRANSMITS {
                    self.pending.push_back(transmit);
                }
                // A full pending queue drops the datagram as ordinary UDP
                // loss: sends are fire-and-forget, never backpressured upward.
                Ok(())
            }
            Err(_) => Err(LinkError::Io),
        }
    }

    pub(crate) fn push_output(&mut self, output: LinkOutput) {
        if self.outputs.len() < MAX_OUTPUTS {
            self.outputs.push_back(output);
        }
    }

    pub(crate) fn pop_output(&mut self) -> Option<LinkOutput> {
        self.outputs.pop_front()
    }
}
