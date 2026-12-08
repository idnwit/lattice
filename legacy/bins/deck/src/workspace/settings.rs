//! The Settings tab in the workspace (specs/features/settings.md, rules 16–18).
//!
//! Settings opens as a tab of one pane, as a file tab does. A second open focuses that tab.
//! It never splits: the tab shows the settings editor only.

use lattice_deck_core::PaneId;

use super::{Content, Workspace};
use crate::settings::text::TAB as SETTINGS_TAB;

impl Workspace {
    /// `⌘,` or the gear: opens the Settings tab, or focuses it when it is open (rule 16).
    pub(crate) fn open_settings(&mut self) -> Option<PaneId> {
        let pane = match self.settings_pane() {
            Some(pane) => pane,
            None => self.push_tab(SETTINGS_TAB.to_owned(), Content::Settings)?,
        };
        self.focus(pane);
        Some(pane)
    }

    /// The pane of the Settings tab, when it is open.
    pub(crate) fn settings_pane(&self) -> Option<PaneId> {
        self.tabs
            .iter()
            .flat_map(|t| t.root.leaves())
            .find(|p| p.content == Content::Settings)
            .map(|p| p.id)
    }

    /// Whether the active tab is the Settings tab (rule 18: the gear shows it).
    pub(crate) fn settings_active(&self) -> bool {
        self.tab()
            .and_then(|t| self.pane(t.focused))
            .is_some_and(|p| p.content == Content::Settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{App, CloseAsk};
    use lattice_deck_ui::workspace::Axis;

    fn echo() -> App {
        App {
            id: "dev.lattice.echo".to_owned(),
            name: "Echo".to_owned(),
        }
    }

    /// specs/features/settings.md, rule 16: a tab; a second open focuses it.
    #[test]
    fn settings_opens_as_a_tab_and_a_second_open_focuses_it() {
        let mut ws = Workspace::default();
        ws.new_tab(echo());
        let pane = ws.open_settings().expect("a settings pane");
        assert_eq!(ws.tabs.len(), 2);
        assert!(ws.settings_active());
        assert_eq!(ws.pane(pane).map(|p| &p.content), Some(&Content::Settings));
        assert_eq!(ws.tabs[1].name, SETTINGS_TAB);

        ws.select(0);
        assert!(!ws.settings_active());
        assert_eq!(ws.open_settings(), Some(pane), "the same tab");
        assert_eq!((ws.tabs.len(), ws.active), (2, 1));
        assert_eq!(ws.settings_pane(), Some(pane));
    }

    /// Rule 16: the Settings tab holds the editor only, and closes without asking.
    #[test]
    fn the_settings_tab_never_splits_and_closes_at_once() {
        let mut ws = Workspace::default();
        ws.open_settings();
        assert_eq!(ws.split(Axis::Row), None);
        assert_eq!(ws.ask_close(), CloseAsk::Closed);
        assert!(ws.tabs.is_empty());
        assert_eq!(ws.settings_pane(), None);
    }
}
