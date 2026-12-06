//! `worker/apps` on the deck: a create's result makes its pane live, panes follow the
//! instance list, and the first list after each link-up reattaches the instances no pane
//! shows (specs/features/workspaces-sessions.md, rules 20–26).
//!
//! A reattached pane gets its viewer before any subscribe. A subscribe that fails ends the
//! link; the next link-up resubscribes every viewer ([`Instances::held`]), these included.

use lattice_app::{AppsAction, InstanceId, InstancePhase, InstanceRecord};
use lattice_builtin_apps::Builtin;
use lattice_deck_core::PaneId;

use super::Instances;
use crate::resubscribe::{code, stream};
use crate::workspace::App;

impl Instances {
    /// A full `worker/apps` state: viewers, notices and panes follow it, then reattach when
    /// it is the first since the link came up.
    pub(super) async fn on_apps(&mut self, bytes: &[u8]) -> Result<(), String> {
        let records = InstanceRecord::decode_list(bytes).unwrap_or_default();
        let listed: Vec<(u64, InstancePhase)> =
            records.iter().map(|r| (r.iid().raw(), r.phase())).collect();
        self.viewers
            .retain(|iid, _| listed.iter().any(|(i, _)| i == iid));
        self.notices
            .retain(|iid| listed.iter().any(|(i, _)| *i == iid));
        self.show_notices();
        self.shared.ws.update(|w| w.instances(&listed));
        if std::mem::take(&mut self.reattach) {
            self.reattach(&records).await?;
        }
        Ok(())
    }

    /// Opens a tab for each listed instance no pane shows, with a viewer from its package,
    /// then subscribes to each state. `Err` only when the link broke while subscribing.
    async fn reattach(&mut self, records: &[InstanceRecord]) -> Result<(), String> {
        let known: Vec<(u64, InstancePhase, &'static Builtin)> =
            records.iter().filter_map(known).collect();
        let listed: Vec<(u64, InstancePhase, App)> = known
            .iter()
            .map(|(iid, phase, b)| (*iid, *phase, App::of(b)))
            .collect();
        let mut opened = Vec::new();
        self.shared.ws.update(|w| opened = w.reattach(&listed));
        let mut viewed = Vec::new();
        for (pane, iid) in opened {
            if let Some((_, _, app)) = known.iter().find(|(i, _, _)| *i == iid)
                && self.reattached(pane, iid, app)
            {
                viewed.push(iid);
            }
        }
        for iid in viewed {
            let s = stream(&format!("inst/{iid}/state"))?;
            self.link()?.subscribe(s).await.map_err(code)?;
        }
        Ok(())
    }

    /// Pane `pane` shows reattached instance `iid`: its viewer starts. False when there is
    /// no viewer: the pane goes.
    fn reattached(&mut self, pane: PaneId, iid: u64, app: &'static Builtin) -> bool {
        match self.viewer(app) {
            Ok(viewer) => {
                self.viewers.insert(iid, viewer);
                true
            }
            Err(e) => {
                // No viewer, no pane. The instance is not this deck's to close.
                tracing::warn!(iid, code = e, "no viewer: instance not reattached");
                self.shared.ws.update(|w| w.remove(pane));
                false
            }
        }
    }

    /// The `create` of `pane` answered: the pane goes live with a viewer and the deck
    /// subscribes, or it shows the failure. An instance a reattached pane already shows
    /// keeps that pane (rule 22).
    pub(super) async fn on_created(
        &mut self,
        pane: PaneId,
        app: &'static Builtin,
        error: Option<String>,
        result: &[u8],
    ) -> Result<(), String> {
        let iid = match (error, lattice_state::decode::<InstanceId>(result)) {
            (None, Ok(iid)) => iid,
            (Some(e), _) => {
                self.shared.ws.update(|w| w.failed(pane, e));
                return Ok(());
            }
            (None, Err(_)) => {
                self.shared
                    .ws
                    .update(|w| w.failed(pane, "deck.iid".to_owned()));
                return Ok(());
            }
        };
        if self.viewers.contains_key(&iid.raw())
            && self.update_ws(|w| w.shown_elsewhere(pane, iid.raw()))
        {
            return Ok(());
        }
        let viewer = match self.viewer(app) {
            Ok(viewer) => viewer,
            Err(e) => {
                // No viewer, no pane: the instance would run unseen.
                self.shared.ws.update(|w| w.failed(pane, e));
                let close = AppsAction::Close { iid };
                self.link()?.apps_action(close).await.map_err(code)?;
                return Ok(());
            }
        };
        if !self.update_ws(|w| w.created(pane, iid.raw())) {
            // The pane went away while creating: the instance has no one to show it.
            let close = AppsAction::Close { iid };
            self.link()?.apps_action(close).await.map_err(code)?;
            return Ok(());
        }
        self.viewers.insert(iid.raw(), viewer);
        let s = stream(&format!("inst/{iid}/state"))?;
        self.link()?.subscribe(s).await.map_err(code)?;
        Ok(())
    }
}

/// A listed instance with the built-in package that has its viewer; `None` when the deck
/// does not hold its package (rule 26).
fn known(r: &InstanceRecord) -> Option<(u64, InstancePhase, &'static Builtin)> {
    let iid = r.iid().raw();
    match r.package().as_ref().and_then(lattice_builtin_apps::by_hash) {
        Some(b) => Some((iid, r.phase(), b)),
        None => {
            tracing::debug!(
                iid,
                app = r.app().as_str(),
                "package not held: not reattached"
            );
            None
        }
    }
}
