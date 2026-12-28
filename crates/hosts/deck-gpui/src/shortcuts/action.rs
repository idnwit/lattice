//! The actions that work, with their platform defaults (SC-1).

use super::chord::{Chord, Key, Mods, NamedKey};

/// Which default column applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// macOS.
    Mac,
    /// Linux and Windows.
    Other,
}

impl Platform {
    /// The platform of a macOS flag.
    pub(crate) const fn from_mac(mac: bool) -> Self {
        if mac { Self::Mac } else { Self::Other }
    }
}

/// Settings group of an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    /// Deck chrome.
    Deck,
    /// Focused terminal.
    Terminal,
}

/// One bindable action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Action {
    /// Open a new tab.
    NewTab,
    /// Ask to force kill the focused tab.
    ForceKillTab,
    /// Move the active tab into its own window, or back (WN-15).
    OpenInNewWindow,
    /// Show or hide the sidebar.
    ToggleSidebar,
    /// Show or hide the tools panel.
    ToggleToolsPanel,
    /// Open or close Deck Settings.
    Settings,
    /// Select worker slot 1 to 9; binds modifiers only (SC-4).
    SelectWorker,
    /// Copy the terminal selection.
    Copy,
    /// Paste the clipboard into the terminal.
    Paste,
    /// Scroll one page up.
    ScrollPageUp,
    /// Scroll one page down.
    ScrollPageDown,
    /// Scroll to the oldest row.
    ScrollTop,
    /// Return to the live screen.
    ScrollBottom,
}

impl Action {
    /// Every action in page order.
    pub(crate) const ALL: [Self; 13] = [
        Self::NewTab,
        Self::ForceKillTab,
        Self::OpenInNewWindow,
        Self::ToggleSidebar,
        Self::ToggleToolsPanel,
        Self::Settings,
        Self::SelectWorker,
        Self::Copy,
        Self::Paste,
        Self::ScrollPageUp,
        Self::ScrollPageDown,
        Self::ScrollTop,
        Self::ScrollBottom,
    ];

    /// Stable identifier used in `shortcuts.toml` and selectors.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::NewTab => "new_tab",
            Self::ForceKillTab => "force_kill_tab",
            Self::OpenInNewWindow => "open_in_new_window",
            Self::ToggleSidebar => "toggle_sidebar",
            Self::ToggleToolsPanel => "toggle_tools_panel",
            Self::Settings => "settings",
            Self::SelectWorker => "select_worker",
            Self::Copy => "copy",
            Self::Paste => "paste",
            Self::ScrollPageUp => "scroll_page_up",
            Self::ScrollPageDown => "scroll_page_down",
            Self::ScrollTop => "scroll_top",
            Self::ScrollBottom => "scroll_bottom",
        }
    }

    /// The action of a stored identifier.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    /// Visible name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::NewTab => "New tab",
            Self::ForceKillTab => "Force kill tab",
            Self::OpenInNewWindow => "Open tab in new window",
            Self::ToggleSidebar => "Show or hide sidebar",
            Self::ToggleToolsPanel => "Show or hide tools panel",
            Self::Settings => "Settings",
            Self::SelectWorker => "Worker 1 to 9",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::ScrollPageUp => "Scroll page up",
            Self::ScrollPageDown => "Scroll page down",
            Self::ScrollTop => "Scroll to top",
            Self::ScrollBottom => "Scroll to bottom",
        }
    }

    /// Settings group.
    pub(crate) const fn group(self) -> Group {
        match self {
            Self::NewTab
            | Self::ForceKillTab
            | Self::OpenInNewWindow
            | Self::ToggleSidebar
            | Self::ToggleToolsPanel
            | Self::Settings
            | Self::SelectWorker => Group::Deck,
            _ => Group::Terminal,
        }
    }

    /// The default chord on `platform`.
    pub(crate) const fn default_chord(self, platform: Platform) -> Chord {
        let mac = matches!(platform, Platform::Mac);
        let primary = if mac { Mods::CMD } else { Mods::CTRL_SHIFT };
        let (mods, key) = match self {
            Self::NewTab => (primary, Key::Char('t')),
            Self::ForceKillTab if mac => (Mods::CMD_SHIFT, Key::Char('w')),
            Self::ForceKillTab => (Mods::CTRL_ALT_SHIFT, Key::Char('w')),
            Self::OpenInNewWindow if mac => (Mods::CMD_SHIFT, Key::Char('o')),
            Self::OpenInNewWindow => (primary, Key::Char('o')),
            Self::ToggleSidebar => (primary, Key::Char('b')),
            Self::ToggleToolsPanel if mac => (Mods::CMD_ALT, Key::Char('b')),
            Self::ToggleToolsPanel => (Mods::CTRL_ALT_SHIFT, Key::Char('b')),
            Self::Settings => (primary, Key::Char(',')),
            Self::SelectWorker => (primary, Key::Digits),
            Self::Copy => (primary, Key::Char('c')),
            Self::Paste => (primary, Key::Char('v')),
            Self::ScrollPageUp => (Mods::SHIFT, Key::Named(NamedKey::PageUp)),
            Self::ScrollPageDown => (Mods::SHIFT, Key::Named(NamedKey::PageDown)),
            Self::ScrollTop => (Mods::SHIFT, Key::Named(NamedKey::Home)),
            Self::ScrollBottom => (Mods::SHIFT, Key::Named(NamedKey::End)),
        };
        Chord { mods, key }
    }
}
