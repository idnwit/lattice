use crate::link::LinkHybrid;
use lattice_hybrid_engine::HybridInput;
use lattice_link_contract::{
    Chain, DatagramIo, LinkError, LinkInput, LinkOutput, NodeId, PathKind, PeerLink, PeerState,
};
use std::time::Duration;

impl<D> PeerLink for LinkHybrid<D>
where
    D: DatagramIo + Send,
{
    fn local_id(&self) -> NodeId {
        self.engine().local_id()
    }

    fn pin(&mut self, now: Duration, peer: NodeId) -> Result<(), LinkError> {
        self.engine_mut().pin(now, peer)?;
        self.pump_reporting();
        Ok(())
    }

    fn unpin(&mut self, now: Duration, peer: NodeId) {
        self.engine_mut().unpin(now, peer);
        self.pump_reporting();
    }

    fn is_pinned(&self, peer: NodeId) -> bool {
        self.engine().is_pinned(peer)
    }

    fn add_chains(
        &mut self,
        now: Duration,
        peer: NodeId,
        chains: &[Chain],
    ) -> Result<(), LinkError> {
        self.engine_mut().add_chains(now, peer, chains)?;
        self.pump_reporting();
        Ok(())
    }

    fn remove_peer(&mut self, now: Duration, peer: NodeId) {
        self.engine_mut().remove_peer(now, peer);
        self.pump_reporting();
    }

    fn send(&mut self, now: Duration, peer: NodeId, bytes: &[u8]) {
        self.engine_mut().send_payload(now, peer, bytes);
        self.pump_reporting();
    }

    fn path(&self, peer: NodeId) -> Option<PathKind> {
        self.engine().path(peer)
    }

    fn state(&self, peer: NodeId) -> Option<PeerState> {
        self.engine().state(peer)
    }

    fn rtt(&self, peer: NodeId) -> Option<Duration> {
        self.engine().rtt(peer)
    }

    fn handle(&mut self, now: Duration, input: LinkInput) {
        match input {
            // IoReady carries the owner's current monotonic time too: feeding
            // it as a timer observation is harmless before deadlines and lets
            // rate-limit windows advance even when no separate timer fired.
            LinkInput::IoReady | LinkInput::Timer => {
                self.engine_mut().handle(HybridInput::Timer { now });
            }
            LinkInput::NetworkChanged => self
                .engine_mut()
                .handle(HybridInput::NetworkChanged { now }),
            LinkInput::LocalAddrs(addrs) => {
                self.engine_mut().handle(HybridInput::LocalAddrs(addrs))
            }
            LinkInput::Invite(secret) => self
                .engine_mut()
                .handle(HybridInput::Invite { now, secret }),
            LinkInput::PairWith { peer, proof } => {
                self.engine_mut()
                    .handle(HybridInput::PairWith { now, peer, proof });
            }
        }
        self.pump_reporting();
    }

    fn poll_output(&mut self) -> Option<LinkOutput> {
        self.pop_output()
    }

    fn deadline(&self) -> Option<Duration> {
        self.engine().deadline()
    }
}
