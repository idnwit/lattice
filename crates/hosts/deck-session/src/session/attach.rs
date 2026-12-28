//! Viewer selection by package id, and the viewer fetches and compiles of
//! one session (PP-46, PP-48, PP-49, PP-59..77).

use std::sync::Arc;

use lattice_app_package::{PKG_FETCH_DEADLINE, PackageId};
use lattice_deck_bridge::DeckBridge;
use lattice_deck_model::DeckModel;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_workspace::InstanceId;

use super::{DeckSession, state_replica};
use crate::directory::Entry;
use crate::fetch::fetch_package;
use crate::slot::InstanceSlot;
use crate::task::open_link;
use crate::viewers::{DeckViewer, Lookup, ViewerPackages};

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Applies a finished fetch or compile; returns whether attachments
    /// change.
    pub(super) fn finish_jobs(&mut self, viewers: &mut ViewerPackages) -> bool {
        let mut finished = false;
        if let Some(fetch) = self.fetches.take_finished() {
            finished = true;
            if let Some((package, len)) = fetch.result {
                // PP-70: only a package matching the asking record is cached.
                let matches = package.manifest().id() == fetch.app;
                if !matches || !viewers.install(package, len) {
                    self.fetches.fail(fetch.id);
                }
            }
        }
        if let Some(compile) = self.compiles.take_finished() {
            finished = true;
            viewers.compiled(compile.id, &compile.app, compile.result);
        }
        // Waiting instances attach, or a failure shows the placeholder.
        self.attachments_stale |= finished;
        finished
    }

    /// Starts the next waiting fetch and compile when none is in flight
    /// (PP-66, PP-76).
    pub(super) fn start_jobs(&mut self, viewers: &mut ViewerPackages) {
        if let Some((id, app)) = self.fetches.next() {
            let deadline = viewers.timer(PKG_FETCH_DEADLINE);
            let rpc = RpcConn::new(self.rpc.conn().clone());
            let (reply, task) = fetch_package(rpc, id, deadline);
            self.fetches.start(id, app, reply);
            self.tasks.push(task);
        }
        if let Some((id, app)) = self.compiles.next() {
            match viewers.compile_task(&id) {
                Some((reply, task)) => {
                    self.compiles.start(id, app, reply);
                    self.tasks.push(task);
                }
                None => self.compiles.fail(id),
            }
        }
    }

    /// The ready viewer of a record's package (PP-46), or `None` while its
    /// fetch or compile is pending (PP-62) or after the unavailable
    /// placeholder is set.
    fn viewer_for(
        &mut self,
        model: &mut DeckModel,
        viewers: &mut ViewerPackages,
        iid: &InstanceId,
        entry: &Entry,
    ) -> Option<(PackageId, DeckViewer)> {
        let Ok(id) = PackageId::parse(&entry.package) else {
            return self.unavailable(model, iid);
        };
        if self.fetches.failed(&id) || self.compiles.failed(&id) {
            return self.unavailable(model, iid);
        }
        let pending = match viewers.lookup(&entry.app, &id) {
            Lookup::Ready(viewer) => return Some((id, viewer)),
            Lookup::Missing => self.fetches.request(id, &entry.app),
            Lookup::Compile => self.compiles.request(id, &entry.app),
            Lookup::Unavailable => false,
        };
        if pending {
            None
        } else {
            self.unavailable(model, iid)
        }
    }

    /// PP-48: renders the unavailable placeholder.
    fn unavailable<T>(&mut self, model: &mut DeckModel, iid: &InstanceId) -> Option<T> {
        drop(model.set_viewer_unavailable(&self.worker, iid, true));
        None
    }

    pub(super) fn attach(
        &mut self,
        model: &mut DeckModel,
        viewers: &mut ViewerPackages,
        iid: InstanceId,
        entry: &Entry,
    ) {
        let Some((package, viewer)) = self.viewer_for(model, viewers, &iid, entry) else {
            return;
        };
        let bridge = state_replica(&iid, viewer.schema()).and_then(|replica| {
            DeckBridge::new(
                &entry.app,
                iid.clone(),
                replica,
                Arc::clone(&viewer.factory),
            )
            .ok()
            .map(|bridge| bridge.with_effect_worker(self.worker.as_str()))
        });
        let Some(bridge) = bridge else {
            drop(model.set_viewer_unavailable(&self.worker, &iid, true));
            return;
        };
        let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
        self.tasks.push(task);
        let mut slot = InstanceSlot::new(package, viewer.schema(), bridge, link);
        slot.apply_settings(viewers);
        self.instances.insert(iid, slot);
    }
}
