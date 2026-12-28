//! The windows of the deck (`docs/specs/ui/14-windows.md`).

use crate::input::ChromeInput;
use crate::types::WorkerId;

/// One window of the deck, named by the content it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum WindowKey {
    /// The main window with the whole shell frame.
    #[default]
    Main,
    /// A detached session: its tab bar and tabs.
    Session {
        /// Worker owning the session.
        worker: WorkerId,
        /// Session id.
        id: String,
    },
    /// A detached tab, without a tab bar.
    Tab {
        /// Worker owning the tab.
        worker: WorkerId,
        /// Tab id.
        id: String,
    },
}

impl WindowKey {
    /// The one worker of a detached window; the main window follows the
    /// active worker and has none.
    pub fn worker(&self) -> Option<&WorkerId> {
        match self {
            Self::Main => None,
            Self::Session { worker, .. } | Self::Tab { worker, .. } => Some(worker),
        }
    }

    /// Whether `chrome` exists in this window (WN-4, WN-19).
    pub(crate) fn offers(&self, chrome: &ChromeInput) -> bool {
        let has_tab_bar = !matches!(self, Self::Tab { .. });
        match chrome {
            ChromeInput::SelectWorker(_)
            | ChromeInput::SelectSession { .. }
            | ChromeInput::SubmitSessionCreate { .. }
            | ChromeInput::OpenAddWorker
            | ChromeInput::OpenProjectCreate => *self == Self::Main,
            ChromeInput::SelectTab { .. } => has_tab_bar,
            ChromeInput::OpenAppPicker(target) => has_tab_bar || target.session().is_none(),
            _ => true,
        }
    }
}

/// Whether `chrome` answers the shared dialogs, which only the window that
/// opened them may do (WN-24).
pub(crate) fn answers_dialog(chrome: &ChromeInput) -> bool {
    matches!(
        chrome,
        ChromeInput::CloseAppPicker
            | ChromeInput::SubmitAppPickerEntry { .. }
            | ChromeInput::CloseRename
            | ChromeInput::SubmitRename { .. }
            | ChromeInput::CloseDestructiveConfirm
            | ChromeInput::SubmitDestructiveConfirm
    )
}
