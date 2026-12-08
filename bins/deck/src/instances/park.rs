//! A switch of the active worker (specs/core/01-connectivity.md, UI rule 13): the old worker's
//! viewers, view trees and waiting closes park with its tabs, and the new worker's come
//! back. When its link comes up the deck resubscribes each parked viewer at the version it
//! holds ([`Instances::held`]), so its panes return as they were. Instance ids are per
//! worker, so nothing of one worker is ever shown under another.

use std::collections::BTreeMap;

use lattice_app::view::ViewTree;
use lattice_deck_core::Notices;
use lattice_key::NodeId;
use lattice_wasm::WasmViewer;

use super::Instances;

/// One worker's instance state while another worker is active.
#[derive(Default)]
pub(super) struct Parked {
    viewers: BTreeMap<u64, WasmViewer>,
    trees: BTreeMap<u64, ViewTree>,
    closes: Vec<u64>,
}

impl Instances {
    /// The active worker moves from `from` to `to`: the link is gone, creates in flight
    /// fail, `from`'s instance state and tabs park, `to`'s come back. Input notices start
    /// over. A switch to the same worker only drops the link.
    pub(crate) fn switch(&mut self, from: Option<NodeId>, to: NodeId) {
        self.unlinked();
        if from == Some(to) {
            return;
        }
        let back = self.parked.remove(&to).unwrap_or_default();
        let mut trees = back.trees;
        self.shared.trees.update(|t| std::mem::swap(t, &mut trees));
        let gone = Parked {
            viewers: std::mem::replace(&mut self.viewers, back.viewers),
            trees,
            closes: std::mem::replace(&mut self.closes, back.closes),
        };
        // With no worker before there is nothing to park: no link ever made an instance.
        if let Some(from) = from {
            self.parked.insert(from, gone);
        }
        self.notices = Notices::default();
        self.show_notices();
        self.shared.ws.update(|w| w.switch(from, to));
    }
}
