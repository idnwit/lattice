//! One persistent platform stream subscription held by the session owner.

use std::task::{Context, Poll};

use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_replica::{Replica, ReplicaInput, ResumePoint};
use lattice_sync_state::Node;

use crate::link::LinkSlot;
use crate::task::{DeckTask, open_link};

/// Replica, channel link, and model-ingestion watermark of one stream.
///
/// The replica itself owns confirmed-state retention and resume. This slot
/// only remembers which confirmed resume point the deck model has already
/// ingested, so reconnects never reapply retained state unless the owner
/// confirms a different incarnation or watermark.
pub(crate) struct StreamSlot {
    replica: Replica,
    link: LinkSlot,
    seen: Option<ResumePoint>,
}

impl StreamSlot {
    /// Opens the first channel of `replica` and returns its driver task.
    pub(crate) fn open<C>(rpc: RpcConn<C>, replica: Replica) -> (Self, DeckTask)
    where
        C: ReliableConn + Sync + 'static,
    {
        let (link, task) = open_link(rpc);
        (
            Self {
                replica,
                link,
                seen: None,
            },
            task,
        )
    }

    /// Moves the subscription to a new connection's `link`, keeping the
    /// replica so its next `hello` resumes from the retained watermark (RC-8).
    pub(crate) fn rebind(&mut self, link: LinkSlot) {
        self.replica.handle(ReplicaInput::ChannelClosed);
        self.link = link;
    }

    /// Pumps every available frame and outbound replica action; never blocks.
    pub(crate) fn pump(&mut self) -> usize {
        self.link
            .pump_with(&mut self.replica, Replica::handle, Replica::poll_output)
    }

    /// Ready when the link can pump.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        self.link.poll_ready(cx)
    }

    /// Applies the newest confirmed state when its resume point was not yet
    /// ingested. `ingest` must replace atomically or fail without mutation.
    /// Returns the ingested root on success.
    pub(crate) fn sync_unseen(&mut self, ingest: impl FnOnce(&Node) -> bool) -> Option<Node> {
        let root = self.replica.state().cloned()?;
        let position = self.replica.resume_point();
        if self.seen == Some(position) {
            return None;
        }
        if !ingest(&root) {
            return None;
        }
        self.seen = Some(position);
        Some(root)
    }
}
