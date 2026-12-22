//! The focus gate of viewer clipboard writes (EF-30 to EF-33): the model
//! decides which pane is focused, and the view decides whether its window is.

use gpui::Context;
use lattice_deck_bridge::EffectOrigin;
use lattice_deck_gpui::ClipboardWrite;
use lattice_deck_model::DeckModel;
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
        let target = origin.and_then(|origin| {
            let placement = focused_placement(&self.model, &origin)?;
            Some((placement, origin.instance().clone()))
        });
        let view = self.view.clone();
        let (Some((placement, instance)), Some(view)) = (target, view) else {
            tracing::info!(
                code = "effect.clipboard_unfocused",
                "clipboard write dropped"
            );
            return;
        };
        // The view may be updating right now, and shows the frame of this
        // step only after it.
        cx.defer(move |cx| {
            let written = view.update(cx, |view, cx| {
                view.write_viewer_clipboard(&placement, &instance, text, cx)
            });
            match written {
                Ok(ClipboardWrite::Written) => {}
                Ok(ClipboardWrite::Background) => {
                    tracing::info!(
                        code = "effect.clipboard_unfocused",
                        "clipboard write dropped"
                    );
                }
                Ok(ClipboardWrite::Unconfirmed) => {
                    tracing::warn!(
                        code = "effect.clipboard_failed",
                        "clipboard write not confirmed"
                    );
                }
                // The view is gone with its window.
                Err(_) => {}
            }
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

/// The placement of `origin`, only while it is the focused pane of the active
/// tab of the active worker (EF-31); a viewer without one has none (EF-32).
fn focused_placement(model: &DeckModel, origin: &EffectOrigin) -> Option<String> {
    if model.active_worker()?.as_str() != origin.worker() {
        return None;
    }
    let frame = model.shell_frame();
    frame
        .workspace()
        .active_tab()?
        .placements()
        .iter()
        .find(|placement| placement.focused() && placement.instance() == origin.instance())
        .map(|placement| placement.id().to_owned())
}

#[cfg(test)]
mod tests {
    use lattice_deck_model::{ChromeInput, LinkState, ShellInput, WorkerConfig, WorkerId};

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
        let mut model = model(&["a", "b"]);
        assert_eq!(
            focused_placement(&model, &origin("a")),
            None,
            "case=unfocused"
        );
        model
            .route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: "placement-1".to_owned(),
            }))
            .expect("placement focuses");
        assert_eq!(
            focused_placement(&model, &origin("a")).as_deref(),
            Some("placement-1"),
            "case=focused"
        );
        assert_eq!(
            focused_placement(&model, &origin("b")),
            None,
            "case=same-iid-other-worker"
        );
    }
}
