//! Workspace frame projection of the active worker.

use lattice_workspace::InstanceId;

use super::{DeckModel, WorkerModel};
use crate::frame::{PlacementContent, PlacementFrame, SessionFrame, TabFrame, WorkspaceFrame};
use crate::surface::{fragment_has_content, project_surface};
use crate::types::ShellSurface;

impl DeckModel {
    /// Projects the active worker's confirmed workspace with device-local
    /// selection flags (PS-50..PS-58).
    ///
    /// Every confirmed session and tab stays accessible on the frame;
    /// `selected` marks the selected session and `active` marks one tab of
    /// that selected session only (WS-26, WS-30).
    pub(super) fn workspace_frame(&self) -> WorkspaceFrame {
        let Some(worker) = self.active() else {
            return WorkspaceFrame::default();
        };
        let id = worker.config.id();
        let selected = worker.selected().map(|session| session.id.clone());
        let active_tab = worker
            .selected()
            .and_then(|session| worker.selection.active_tab(session))
            .map(|tab| tab.id.clone());
        let sessions = worker
            .workspace
            .sessions
            .iter()
            .map(|session| {
                let session_selected = selected.as_deref() == Some(session.id.as_str());
                let session_elsewhere = self.shown_in(id, session, None) != self.current_window;
                let tabs = session
                    .tabs
                    .iter()
                    .map(|tab| {
                        let active =
                            session_selected && active_tab.as_deref() == Some(tab.id.as_str());
                        let elsewhere =
                            self.shown_in(id, session, Some(tab)) != self.current_window;
                        TabFrame::new(
                            tab.id.clone(),
                            tab.title.clone(),
                            tab.placements
                                .iter()
                                .map(|placement| {
                                    PlacementFrame::new(
                                        placement.id.clone(),
                                        placement.instance.clone(),
                                        placement_content(worker, &placement.instance),
                                        worker.notices.get(&placement.instance).cloned(),
                                        !elsewhere
                                            && worker.selection.focus.placement()
                                                == Some(placement.id.as_str()),
                                        worker.config.link().clone(),
                                    )
                                })
                                .collect(),
                            active,
                            elsewhere,
                        )
                    })
                    .collect();
                SessionFrame::new(
                    session.id.clone(),
                    session.title.clone(),
                    tabs,
                    session_selected,
                    session_elsewhere,
                )
            })
            .collect();
        WorkspaceFrame::new(sessions)
    }
}

fn placement_content(worker: &WorkerModel, instance: &InstanceId) -> PlacementContent {
    let Some(record) = worker.directory.get(instance) else {
        return PlacementContent::AbsentInstance;
    };
    let viewer = worker.viewers.get(instance);
    let incompatible = viewer.and_then(|viewer| viewer.incompatible);
    // An incompatible tree cleared the baseline (VE-20), so no nodes remain.
    let nodes = viewer
        .and_then(|viewer| viewer.baseline.as_ref())
        .and_then(|tree| project_surface(tree, ShellSurface::Main).ok())
        .filter(|nodes| fragment_has_content(nodes));
    if record.phase() == crate::types::InstancePhase::Failed {
        return PlacementContent::FailedInstance {
            app: record.app().to_owned(),
            nodes: nodes.unwrap_or_default(),
            incompatible,
        };
    }
    if viewer.is_some_and(|viewer| viewer.unavailable) {
        return PlacementContent::Unavailable {
            app: record.app().to_owned(),
        };
    }
    if let Some(vocabulary_version) = incompatible {
        return PlacementContent::Incompatible { vocabulary_version };
    }
    match nodes {
        Some(nodes) => PlacementContent::Ready {
            app: record.app().to_owned(),
            nodes,
        },
        None => PlacementContent::Empty,
    }
}
