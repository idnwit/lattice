//! Schema-version-1 platform replicas and confirmed snapshot ingestion.

use lattice_deck_model::DeckModel;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_replica::{Replica, ReplicaConfig};
use lattice_sync_state::Registry;
use lattice_workspace::{
    INSTANCES_STREAM, InstanceId, PROJECTS_STREAM, ProjectCreateRequest, ProjectError,
    ProjectRemoveRequest, ProjectRenameRequest, SessionCreateRequest, SessionKillRequest,
    SessionRenameRequest, TabCloseRequest, TabKillRequest, TabRenameRequest, WORKSPACE_STREAM,
    WorkspaceError, instance_state_stream_name, instances_registry_v1, projects_registry_v1,
    workspace_registry_v1,
};

use super::DeckSession;
use crate::directory::entries;
use crate::platform::{CallReceiver, PlatformRpc};
use crate::task::DeckTask;
use crate::viewers::AppSchema;

/// Schema version of `/instances` (ID-20).
const DIRECTORY_SCHEMA_VERSION: u32 = 1;

/// Schema version of `/workspace` (WSPC-19).
const WORKSPACE_SCHEMA_VERSION: u32 = 1;

/// Schema version of `/projects` (PJ-12).
const PROJECTS_SCHEMA_VERSION: u32 = 1;

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Starts `project.create` on this worker's connection (PJR-3).
    ///
    /// Returns the outcome receiver and the [`DeckTask`] the host must spawn
    /// on its executor. The session never mutates the model, retries, or
    /// sequences the action; the host correlates the one outcome.
    pub fn start_project_create(
        &self,
        request: ProjectCreateRequest,
    ) -> (CallReceiver<String, ProjectError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).project_create(request)
    }

    /// Starts `project.rename` on this worker's connection (PJR-3).
    pub fn start_project_rename(
        &self,
        request: ProjectRenameRequest,
    ) -> (CallReceiver<(), ProjectError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).project_rename(request)
    }

    /// Starts `project.remove` on this worker's connection (PJR-3).
    pub fn start_project_remove(
        &self,
        request: ProjectRemoveRequest,
    ) -> (CallReceiver<(), ProjectError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).project_remove(request)
    }

    /// Starts `workspace.session.create` on this worker's connection (WSR-1).
    ///
    /// Returns the outcome receiver and the [`DeckTask`] the host must spawn
    /// on its executor. The session never mutates the model, retries, or
    /// sequences the action; the host correlates the one outcome.
    pub fn start_session_create(
        &self,
        request: SessionCreateRequest,
    ) -> (CallReceiver<String, WorkspaceError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).session_create(request)
    }

    /// Starts `workspace.session.rename` on this worker's connection (WSR-1).
    pub fn start_session_rename(
        &self,
        request: SessionRenameRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).session_rename(request)
    }

    /// Starts `workspace.session.kill` on this worker's connection (WSR-1).
    pub fn start_session_kill(
        &self,
        request: SessionKillRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).session_kill(request)
    }

    /// Starts `workspace.tab.rename` on this worker's connection (WSR-1).
    pub fn start_tab_rename(
        &self,
        request: TabRenameRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).tab_rename(request)
    }

    /// Starts `workspace.tab.close` on this worker's connection (WSR-1).
    pub fn start_tab_close(
        &self,
        request: TabCloseRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).tab_close(request)
    }

    /// Starts `workspace.tab.kill` on this worker's connection (WSR-1).
    pub fn start_tab_kill(
        &self,
        request: TabKillRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        PlatformRpc::new(RpcConn::new(self.rpc.conn().clone())).tab_kill(request)
    }
}

impl<C> DeckSession<C> {
    /// Ingests a moved directory into the model and the record table.
    pub(super) fn sync_directory(&mut self, model: &mut DeckModel) -> bool {
        let worker = self.worker.clone();
        let ingested = self
            .directory
            .sync_unseen(|root| model.ingest_directory(&worker, root).is_ok());
        let Some(root) = ingested else {
            return false;
        };
        self.records = entries(&root);
        self.attachments_stale = true;
        true
    }

    /// Ingests a moved workspace and marks attachments stale: placements are
    /// the attachment demand side of `DeckModel::needs_viewer`.
    pub(super) fn sync_workspace(&mut self, model: &mut DeckModel) -> bool {
        let Some(workspace) = self.workspace.as_mut() else {
            return false;
        };
        let worker = self.worker.clone();
        let changed = workspace
            .sync_unseen(|root| model.ingest_workspace(&worker, root).is_ok())
            .is_some();
        self.attachments_stale |= changed;
        changed
    }

    /// Ingests a moved project map. Projects do not themselves change viewer
    /// attachment demand, so they never mark attachments stale.
    pub(super) fn sync_projects(&mut self, model: &mut DeckModel) -> bool {
        let Some(projects) = self.projects.as_mut() else {
            return false;
        };
        let worker = self.worker.clone();
        projects
            .sync_unseen(|root| model.ingest_projects(&worker, root).is_ok())
            .is_some()
    }
}

/// Configuration of the `/instances` replica.
pub(super) fn directory_config() -> ReplicaConfig {
    platform_config(
        INSTANCES_STREAM,
        DIRECTORY_SCHEMA_VERSION,
        instances_registry_v1(),
    )
}

/// Configuration of the `/workspace` replica.
pub(super) fn workspace_config() -> ReplicaConfig {
    platform_config(
        WORKSPACE_STREAM,
        WORKSPACE_SCHEMA_VERSION,
        workspace_registry_v1(),
    )
}

/// Configuration of the `/projects` replica.
pub(super) fn projects_config() -> ReplicaConfig {
    platform_config(
        PROJECTS_STREAM,
        PROJECTS_SCHEMA_VERSION,
        projects_registry_v1(),
    )
}

fn platform_config(stream: &str, schema_version: u32, registry: Registry) -> ReplicaConfig {
    ReplicaConfig {
        stream: stream.to_owned(),
        schema_version,
        registry,
    }
}

/// A fresh `/instances/<iid>/state` replica with the app's state schema.
pub(super) fn state_replica(iid: &InstanceId, schema: AppSchema) -> Option<Replica> {
    Replica::new(ReplicaConfig {
        stream: instance_state_stream_name(iid),
        schema_version: schema.schema_version,
        registry: (schema.registry)(),
    })
    .ok()
}
