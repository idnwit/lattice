//! Viewer selection by package id and the viewer fetches of one session
//! (PP-46, PP-48, PP-49, PP-59..69).

use std::sync::Arc;

use lattice_app_package::{PKG_FETCH_DEADLINE, PackageId};
use lattice_deck_bridge::DeckBridge;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_workspace::InstanceId;

use super::{DeckSession, state_replica};
use crate::directory::Entry;
use crate::fetch::fetch_package;
use crate::slot::InstanceSlot;
use crate::task::open_link;
use crate::viewers::{DeckViewer, Lookup};

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Applies a finished viewer fetch; returns whether attachments change.
    pub(super) fn finish_fetch(&mut self) -> bool {
        let Some(fetched) = self.fetches.take_finished() else {
            return false;
        };
        if let Some(package) = fetched {
            self.viewers.install(package);
        }
        // Waiting instances attach, or a failure shows the placeholder.
        self.attachments_stale = true;
        true
    }

    /// Starts the next waiting viewer fetch when none is in flight (PP-66).
    pub(super) fn start_fetch(&mut self) {
        let Some(id) = self.fetches.next() else {
            return;
        };
        let deadline = self.viewers.timer(PKG_FETCH_DEADLINE);
        let rpc = RpcConn::new(self.rpc.conn().clone());
        let (reply, task) = fetch_package(rpc, id, deadline);
        self.fetches.start(id, reply);
        self.tasks.push(task);
    }

    /// The ready viewer of a record's package (PP-46), or `None` while its
    /// fetch is pending (PP-62) or after the unavailable placeholder is set.
    fn viewer_for(&mut self, iid: &InstanceId, entry: &Entry) -> Option<DeckViewer> {
        let lookup = match PackageId::parse(&entry.package) {
            Ok(id) if self.fetches.failed(&id) => Lookup::Unavailable,
            Ok(id) => match self.viewers.lookup(&entry.app, &id) {
                Lookup::Missing => {
                    self.fetches.request(id);
                    return None;
                }
                lookup => lookup,
            },
            Err(_) => Lookup::Unavailable,
        };
        match lookup {
            Lookup::Ready(viewer) => Some(viewer),
            Lookup::Missing | Lookup::Unavailable => {
                // PP-48: render the unavailable placeholder.
                drop(self.model.set_viewer_unavailable(&self.worker, iid, true));
                None
            }
        }
    }

    pub(super) fn attach(&mut self, iid: InstanceId, entry: &Entry) {
        let Some(viewer) = self.viewer_for(&iid, entry) else {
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
        });
        let Some(bridge) = bridge else {
            drop(self.model.set_viewer_unavailable(&self.worker, &iid, true));
            return;
        };
        let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
        self.tasks.push(task);
        self.instances
            .insert(iid, InstanceSlot::new(viewer.schema(), bridge, link));
    }
}
