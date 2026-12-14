//! Session construction, including the transitional fixture-workspace mode.

use std::collections::BTreeMap;

use lattice_deck_model::{DeckModel, LinkState, WorkerConfig, WorkerId};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;

use super::DeckSession;
use super::platform::{directory_replica, projects_replica, workspace_replica};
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
    /// the embedded packages (PP-12); `title` and `link` are the worker's
    /// chrome metadata.
    pub fn new(
        rpc: RpcConn<C>,
        id: WorkerId,
        title: impl Into<String>,
        link: LinkState,
        viewers: ViewerPackages,
    ) -> Self {
        Self::build(rpc, id, title, link, viewers, true)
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
        title: impl Into<String>,
        link: LinkState,
        viewers: ViewerPackages,
    ) -> Self {
        Self::build(rpc, id, title, link, viewers, false)
    }

    fn build(
        rpc: RpcConn<C>,
        id: WorkerId,
        title: impl Into<String>,
        link: LinkState,
        viewers: ViewerPackages,
        replicate_platform: bool,
    ) -> Self {
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(id.clone(), title, link));
        let (directory, directory_task) =
            StreamSlot::open(RpcConn::new(rpc.conn().clone()), directory_replica());
        let offer = offer_inventory(RpcConn::new(rpc.conn().clone()), &viewers.embedded());
        let mut tasks = vec![directory_task, offer];
        let mut workspace = None;
        let mut projects = None;
        if replicate_platform {
            let (slot, task) =
                StreamSlot::open(RpcConn::new(rpc.conn().clone()), workspace_replica());
            workspace = Some(slot);
            tasks.push(task);
            let (slot, task) =
                StreamSlot::open(RpcConn::new(rpc.conn().clone()), projects_replica());
            projects = Some(slot);
            tasks.push(task);
        }
        Self {
            rpc,
            worker: id,
            model,
            viewers,
            fetches: Jobs::default(),
            compiles: Jobs::default(),
            directory,
            workspace,
            projects,
            records: BTreeMap::new(),
            attachments_stale: false,
            env_stale: false,
            instances: BTreeMap::new(),
            tasks,
        }
    }
}
