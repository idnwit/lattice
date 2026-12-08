use crate::link::LinkHybrid;
use lattice_hybrid_engine::HybridInput;
use lattice_link_contract::{
    CallId, Contact, DatagramIo, LinkError, LinkInput, LinkOutput, NodeId, PeerLink,
};
use std::time::Duration;

impl<D> PeerLink for LinkHybrid<D>
where
    D: DatagramIo + Send,
{
    fn local_id(&self) -> NodeId {
        self.engine().local_id()
    }

    fn handle(&mut self, now: Duration, _wall_ms: u64, input: LinkInput) {
        match input {
            LinkInput::IoReady => {}
            LinkInput::Timer => self.engine_mut().handle(HybridInput::Timer { now }),
            LinkInput::NetworkChanged => self
                .engine_mut()
                .handle(HybridInput::NetworkChanged { now }),
            LinkInput::LocalAddrs(addrs) => {
                self.engine_mut().handle(HybridInput::LocalAddrs(addrs))
            }
        }
        if let Err(error) = self.pump() {
            self.push_output(LinkOutput::Error { error });
        }
    }

    fn poll_output(&mut self) -> Option<LinkOutput> {
        self.pop_output()
    }

    fn open(
        &mut self,
        _now: Duration,
        _wall_ms: u64,
        peer: NodeId,
        contact: Contact,
    ) -> Result<CallId, LinkError> {
        let call = self.engine_mut().open(peer, contact)?;
        self.pump()?;
        Ok(call)
    }

    fn send(
        &mut self,
        _now: Duration,
        _wall_ms: u64,
        peer: NodeId,
        bytes: &[u8],
    ) -> Result<(), LinkError> {
        self.engine_mut().send_payload(peer, bytes)?;
        self.pump()?;
        Ok(())
    }

    fn deadline(&self) -> Option<Duration> {
        self.engine().deadline()
    }
}
