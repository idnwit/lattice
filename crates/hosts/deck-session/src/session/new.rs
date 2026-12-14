//! Session construction, including the transitional fixture-workspace mode.

use std::collections::BTreeMap;

use lattice_deck_model::WorkerId;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;

use super::DeckSession;
use super::create::Creates;
use super::platform::{directory_config, projects_config, workspace_config};
use crate::fetch::offer_inventory;
use crate::jobs::Jobs;
use crate::stream::StreamSlot;
use crate::viewers::ViewerPackages;

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Creates the session for worker `id`, its `/instances`, `/workspace`,
    /// and `/projects` subscription tasks, and the `pkg.inventory` offer of
    /// the embedded packages (PP-12).
    ///
    /// The session borrows the deck-wide model and viewer sources; the host
    /// upserts the worker's chrome metadata into the model before
    /// construction and keeps both across connections.
    pub fn new(rpc: RpcConn<C>, id: WorkerId, viewers: &ViewerPackages) -> Self {
        Self::build(rpc, id, viewers, true)
    }

    /// Transitional constructor for hosts that still inject a fixture
    /// `/workspace` themselves while project and session creation is absent.
    ///
    /// It keeps the pre-WP10 behavior: only `/instances` and attached state
    /// streams replicate here. New deck code uses [`Self::new`]; the fixture
    /// host flip happens after creation UI and RPC land.
    pub fn new_with_manual_workspace(
        rpc: RpcConn<C>,
        id: WorkerId,
        viewers: &ViewerPackages,
    ) -> Self {
        Self::build(rpc, id, viewers, false)
    }

    fn build(
        rpc: RpcConn<C>,
        id: WorkerId,
        viewers: &ViewerPackages,
        replicate_platform: bool,
    ) -> Self {
        let embedded = viewers.embedded();
        let (directory, directory_task) =
            StreamSlot::open(RpcConn::new(rpc.conn().clone()), directory_config);
        let offer = offer_inventory(RpcConn::new(rpc.conn().clone()), &embedded);
        let mut tasks = vec![directory_task, offer];
        let mut workspace = None;
        let mut projects = None;
        if replicate_platform {
            let (slot, task) = StreamSlot::open(RpcConn::new(rpc.conn().clone()), workspace_config);
            workspace = Some(slot);
            tasks.push(task);
            let (slot, task) = StreamSlot::open(RpcConn::new(rpc.conn().clone()), projects_config);
            projects = Some(slot);
            tasks.push(task);
        }
        Self {
            rpc,
            worker: id,
            embedded,
            fetches: Jobs::default(),
            compiles: Jobs::default(),
            directory,
            workspace,
            projects,
            records: BTreeMap::new(),
            attachments_stale: false,
            env_stale: false,
            instances: BTreeMap::new(),
            creates: Creates::default(),
            tasks,
        }
    }
}
