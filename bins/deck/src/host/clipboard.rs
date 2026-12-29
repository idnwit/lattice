//! The focus gate of viewer clipboard writes (EF-30 to EF-33): the model
//! decides which pane is focused, and the view decides whether its window is.

use gpui::Context;
use lattice_deck_bridge::EffectOrigin;
use lattice_deck_gpui::ClipboardWrite;
use lattice_deck_model::{DeckModel, WindowKey, WorkerId};
use lattice_reliable_contract::ReliableConn;

use super::DeckHost;

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Hands a write from the focused pane to the view, and drops any other.
    pub(super) fn viewer_clipboard(
        &mut self,
        origin: Option<EffectOrigin>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let panes = origin.map_or_else(Vec::new, |origin| {
            focused_panes(&self.model, &origin)
                .into_iter()
                .filter_map(|(window, placement)| {
                    Some((self.view(&window)?, placement, origin.instance().clone()))
                })
                .collect()
        });
        // The view may be updating right now, and shows the frame of this
        // step only after it.
        cx.defer(move |cx| {
            for (view, placement, instance) in panes {
                let text = text.clone();
                let written = view.update(cx, |view, cx| {
                    view.write_viewer_clipboard(&placement, &instance, text, cx)
                });
                if written == ClipboardWrite::Written {
                    return;
                }
            }
            tracing::info!(
                code = "effect.clipboard_unfocused",
                "clipboard write dropped"
            );
        });
    }
}

#[cfg(test)]
impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Applies one clipboard effect as if `instance`'s viewer on the active
    /// worker had asked for it.
    pub(crate) fn viewer_copies(
        &mut self,
        instance: lattice_workspace::InstanceId,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let origin = self
            .model
            .active_worker()
            .map(|worker| EffectOrigin::new(worker.as_str(), instance));
        self.viewer_clipboard(origin, text.to_owned(), cx);
    }
}

/// Each window that shows `origin` as its focused pane, with the placement
/// (EF-31, EF-34); a viewer without one has none (EF-32).
fn focused_panes(model: &DeckModel, origin: &EffectOrigin) -> Vec<(WindowKey, String)> {
    let Some(worker) = WorkerId::new(origin.worker()) else {
        return Vec::new();
    };
    [WindowKey::Main]
        .iter()
        .chain(model.detached_windows())
        .filter_map(|window| {
            let placement = model.focused_placement(window, &worker, origin.instance())?;
            Some((window.clone(), placement.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use lattice_deck_model::{LinkState, WorkerConfig};

    use super::*;
    use crate::fixtures::{demo_iid, workspace};

    fn model(workers: &[&str]) -> DeckModel {
        let mut model = DeckModel::default();
        for name in workers {
            let id = WorkerId::new(name).expect("worker id");
            let link = LinkState::Connecting;
            model.upsert_worker(WorkerConfig::new(id.clone(), *name, link));
            model
                .ingest_workspace(&id, &workspace())
                .expect("fixture workspace");
        }
        model
    }

    fn origin(worker: &str) -> EffectOrigin {
        EffectOrigin::new(worker, demo_iid())
    }

    #[test]
    fn ef_31_only_the_focused_pane_of_the_active_worker_may_write() {
        let model = model(&["a", "b"]);
        // FU-21: the visible pane of the selected session is focused as soon
        // as the workspace lands; a click is not what focuses it.
        assert_eq!(
            focused_panes(&model, &origin("a")),
            [(WindowKey::Main, "placement-1".to_owned())],
            "case=focused"
        );
        assert_eq!(
            focused_panes(&model, &origin("b")),
            [],
            "case=same-iid-other-worker"
        );
        let unfocused = EffectOrigin::new(
            "a",
            lattice_app_host::scoped_iid(
                lattice_app_package::InstanceMode::Worker,
                "lattice.terminal",
                None,
            ),
        );
        assert_eq!(
            focused_panes(&model, &unfocused),
            [],
            "case=unfocused-instance"
        );
    }
}
