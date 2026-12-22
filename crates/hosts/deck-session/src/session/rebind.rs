//! Rebuild of the binding on a new worker connection (RC rebuild steps).

use lattice_deck_model::DeckModel;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;

use super::DeckSession;
use crate::fetch::offer_inventory;
use crate::jobs::Jobs;
use crate::queue::INTENT_RESET;
use crate::task::open_link;

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Rebuilds this binding on a new connection to the same worker, as an
    /// RL-15 re-dial delivers it (`docs/specs/ui/06-reconnect.md`).
    ///
    /// Unstarted tasks, viewer fetches, and intent channels of the old
    /// connection are dropped; every unanswered intent is reported as
    /// `intent.reset` and never re-sent (RC-10, FB-24). The embedded
    /// packages are offered again (PP-12). `/instances`, `/workspace`,
    /// `/projects`, and every attached state subscription reopen. Retained
    /// replicas resume from their watermarks (RC-8); a terminally failed
    /// platform replica becomes a fresh seeded subscription (SP-115). Shown
    /// content stays until the new replicas confirm state (RC-11).
    ///
    /// A session built with the transitional manual-workspace constructor has
    /// no platform stream slots for `/workspace` and `/projects`; those hosts
    /// keep feeding the fixture through [`Self::ingest_workspace`].
    pub fn rebind(&mut self, rpc: RpcConn<C>, model: &mut DeckModel) {
        self.tasks.clear();
        self.fetches = Jobs::default();
        self.rpc = rpc;
        let embedded = self.embedded.clone();
        self.tasks.push(offer_inventory(
            RpcConn::new(self.rpc.conn().clone()),
            &embedded,
        ));
        let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
        self.directory.rebind(link);
        self.tasks.push(task);
        if let Some(workspace) = self.workspace.as_mut() {
            let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
            workspace.rebind(link);
            self.tasks.push(task);
        }
        if let Some(projects) = self.projects.as_mut() {
            let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
            projects.rebind(link);
            self.tasks.push(task);
        }
        for (iid, slot) in &mut self.instances {
            for label in slot.queue.abandon() {
                // The instance is in the directory, so recording succeeds.
                drop(model.record_refusal(&self.worker, iid, INTENT_RESET, &label));
            }
            let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
            self.tasks.push(task);
            slot.rebind(link);
        }
        // Active creation sequences never resume across connections: every
        // in-flight outcome becomes unknown transport-class (R6 conservative
        // semantics), with known instance ids preserved in the failure.
        self.fail_creates_transport();
        // Viewers that failed to fetch on the old connection may fetch again.
        self.attachments_stale = true;
    }
}
