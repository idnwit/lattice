use lattice_hybrid_engine::{HybridEngine, HybridInput, HybridOutput};
use lattice_link_contract::{
    DatagramEvent, DatagramIo, LinkError, LinkOutput, SendOutcome, Transmit,
};
use std::collections::VecDeque;

const MAX_PENDING_TRANSMITS: usize = 64;
const MAX_OUTPUTS: usize = 256;

/// Generic wiring from raw datagram I/O plus [`HybridEngine`] to [`PeerLink`](lattice_link_contract::PeerLink).
#[derive(Debug)]
pub struct LinkHybrid<D: DatagramIo> {
    io: D,
    engine: HybridEngine,
    pending: VecDeque<Transmit>,
    outputs: VecDeque<LinkOutput>,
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
        }
    }

    /// Raw link implementation.
    #[must_use]
    pub const fn io(&self) -> &D {
        &self.io
    }

    /// Sans-IO engine.
    #[must_use]
    pub const fn engine(&self) -> &HybridEngine {
        &self.engine
    }

    /// Mutable sans-IO engine for tests and owner setup.
    pub const fn engine_mut(&mut self) -> &mut HybridEngine {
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

        loop {
            let event = match self.io.try_recv() {
                Ok(Some(event)) => event,
                Ok(None) => break,
                Err(_) => break,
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

        while let Some(output) = self.engine.poll_output() {
            match output {
                HybridOutput::Transmit(transmit) => self.send_transmit(transmit)?,
                HybridOutput::Datagram { peer, bytes } => {
                    self.push_output(LinkOutput::Datagram { peer, bytes });
                }
                HybridOutput::Status { peer, status } => {
                    self.push_output(LinkOutput::Status { peer, status });
                }
                HybridOutput::Dial { call, peer, result } => {
                    self.push_output(LinkOutput::Dial { call, peer, result });
                }
            }
        }
        Ok(())
    }

    fn send_transmit(&mut self, transmit: Transmit) -> Result<(), LinkError> {
        match self.io.try_send(&transmit) {
            Ok(SendOutcome::Sent) => Ok(()),
            Ok(SendOutcome::WouldBlock) => {
                if self.pending.len() < MAX_PENDING_TRANSMITS {
                    self.pending.push_back(transmit);
                    Ok(())
                } else {
                    Err(LinkError::WouldBlock)
                }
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
