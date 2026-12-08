//! The tree's items: workspaces, sessions and tabs, with their ids.

use serde::{Deserialize, Serialize};

use super::Layout;

macro_rules! tree_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub(super) u64);

        impl $name {
            /// Wraps a raw id.
            pub fn from_raw(raw: u64) -> Self {
                Self(raw)
            }

            /// The raw id.
            pub fn raw(self) -> u64 {
                self.0
            }
        }
    };
}

tree_id!(
    /// A workspace id, unique in its tree.
    WorkspaceId
);
tree_id!(
    /// A session id, unique in its tree.
    SessionId
);
tree_id!(
    /// A tab id, unique in its tree.
    TabId
);

/// A workspace: one folder on the worker and an ordered list of sessions (03-sessions.md,
/// rule 37).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub(super) id: WorkspaceId,
    pub(super) name: String,
    pub(super) folder: String,
    #[serde(rename = "session", default)]
    pub(super) sessions: Vec<Session>,
}

impl Workspace {
    /// Its id.
    pub fn id(&self) -> WorkspaceId {
        self.id
    }
    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Its folder path on the worker.
    pub fn folder(&self) -> &str {
        &self.folder
    }
    /// Its sessions, in order.
    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }
}

/// A session: an ordered list of tabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub(super) id: SessionId,
    pub(super) name: String,
    #[serde(rename = "tab", default)]
    pub(super) tabs: Vec<Tab>,
}

impl Session {
    /// Its id.
    pub fn id(&self) -> SessionId {
        self.id
    }
    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Its tabs, in order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }
}

/// A tab: exactly one layout, whose slots name instances on this worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub(super) id: TabId,
    pub(super) name: String,
    pub(super) layout: Layout,
}

impl Tab {
    /// Its id.
    pub fn id(&self) -> TabId {
        self.id
    }
    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Its layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
}
