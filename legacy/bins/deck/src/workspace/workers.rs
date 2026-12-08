//! Tabs belong to their worker (specs/core/01-connectivity.md, UI rule 13).
//!
//! The workspace shows the active worker's tabs; the other workers' wait here, parked, as
//! they were. A switch parks the shown set and brings the new worker's back, discarding
//! nothing. Tab numbers stay unique across workers, so a pane id names one pane.
//! The Settings tab is the deck's: it moves along to the shown set.
//!
//! Tabs opened with no worker at all go to the first worker that turns active.

use lattice_key::NodeId;

use super::{Content, Tab, Workspace};

/// One worker's tabs while another worker is active.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Parked {
    tabs: Vec<Tab>,
    active: usize,
}

impl Workspace {
    /// The active worker moves from `from` to `to`: `from`'s tabs park, `to`'s return as
    /// they were. A pending close confirmation is dropped. Nothing changes when `from` is
    /// `to`; with no `from` the shown tabs become `to`'s.
    pub(crate) fn switch(&mut self, from: Option<NodeId>, to: NodeId) {
        if from == Some(to) {
            return;
        }
        self.confirming = None;
        let settings = self.take_settings();
        if let Some(from) = from {
            let back = self.parked.remove(&to).unwrap_or_default();
            let gone = Parked {
                tabs: std::mem::replace(&mut self.tabs, back.tabs),
                active: std::mem::replace(&mut self.active, back.active),
            };
            self.parked.insert(from, gone);
        }
        if let Some((tab, was_active)) = settings {
            self.tabs.push(tab);
            if was_active {
                self.active = self.tabs.len().saturating_sub(1);
            }
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
    }

    /// Takes the Settings tab out of the shown set, with whether it was active.
    fn take_settings(&mut self) -> Option<(Tab, bool)> {
        let i = self.tabs.iter().position(|t| {
            t.root
                .leaves()
                .iter()
                .any(|p| p.content == Content::Settings)
        })?;
        let was_active = i == self.active;
        let tab = self.tabs.remove(i);
        if self.active > i {
            self.active = self.active.saturating_sub(1);
        }
        Some((tab, was_active))
    }
}

#[cfg(test)]
mod tests {
    use lattice_deck_core::PaneId;
    use lattice_key::{NodeKey, SecretKeyBytes};

    use super::*;
    use crate::workspace::App;

    fn worker(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    fn app(name: &str) -> App {
        App {
            id: format!("dev.lattice.{}", name.to_lowercase()),
            name: name.to_owned(),
        }
    }

    fn names(ws: &Workspace) -> Vec<&str> {
        ws.tabs.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn a_switch_parks_the_old_tabs_and_brings_them_back_as_they_were() {
        let (a, b) = (worker(1), worker(2));
        let mut ws = Workspace::default();
        ws.switch(None, a);
        ws.new_tab(app("Terminal"));
        ws.created("1.1".parse().unwrap(), 3);
        ws.new_tab(app("Echo"));
        ws.select(0);
        let on_a = ws.clone();

        ws.switch(Some(a), b);
        assert!(ws.tabs.is_empty(), "b has no tabs yet");
        assert_eq!(ws.new_tab(app("Echo")), "3.1".parse::<PaneId>().ok());

        ws.switch(Some(b), a);
        assert_eq!(names(&ws), ["Terminal", "Echo"]);
        assert_eq!(ws.active, 0);
        assert_eq!(ws.tabs, on_a.tabs, "same tabs, panes and focus");

        ws.switch(Some(a), b);
        assert_eq!(names(&ws), ["Echo"]);
        assert!(ws.pane("1.1".parse().unwrap()).is_none(), "a's pane hidden");
    }

    #[test]
    fn tabs_opened_with_no_worker_go_to_the_first_one() {
        let mut ws = Workspace::default();
        ws.new_tab(app("Terminal"));
        ws.switch(None, worker(1));
        assert_eq!(names(&ws), ["Terminal"]);
        ws.switch(Some(worker(1)), worker(1));
        assert_eq!(names(&ws), ["Terminal"], "the same worker changes nothing");
    }

    #[test]
    fn settings_stays_across_a_switch_and_a_pending_close_drops() {
        let (a, b) = (worker(1), worker(2));
        let mut ws = Workspace::default();
        ws.switch(None, a);
        ws.new_tab(app("Terminal"));
        ws.created("1.1".parse().unwrap(), 3);
        ws.ask_close();
        ws.open_settings();
        ws.switch(Some(a), b);
        assert!(ws.settings_active(), "Settings stays shown");
        assert_eq!(ws.confirming, None);
        ws.switch(Some(b), a);
        assert_eq!(names(&ws), ["Terminal", "Settings"]);
        assert!(ws.settings_active());
    }
}
