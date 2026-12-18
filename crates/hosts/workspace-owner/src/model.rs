//! The typed workspace tree and its projection onto the schema-version-1
//! `/workspace` node tree (WSPC-2, schema table).

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};

/// The surface of every placement in schema version 1 (WSPC-7).
const MAIN_SURFACE: &str = "main";

/// The authoritative workspace: ordered sessions in display order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Model {
    pub(crate) sessions: Vec<Session>,
}

/// One session of one project (WSPC-36).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) project: String,
    pub(crate) title: String,
    pub(crate) tabs: Vec<Tab>,
}

/// One tab and its flat ordered placements (WSPC-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tab {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) placements: Vec<Placement>,
}

/// One attachment of an instance's `main` surface (WSPC-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    pub(crate) id: String,
    pub(crate) instance: String,
}

/// Position of a tab: session index, tab index.
pub(crate) type TabAt = (usize, usize);

/// Position of a placement: session index, tab index, placement index.
pub(crate) type PlacementAt = (usize, usize, usize);

impl Model {
    /// Parses a schema-version-1 root node back into the typed model; the
    /// caller validated the tree against the workspace registry, so every
    /// field is present and correctly shaped. `None` rejects a tree the
    /// validator would already have refused.
    pub(crate) fn from_node(node: &Node) -> Option<Self> {
        let Node::Object(root) = node else {
            return None;
        };
        if root.type_name != "workspace" {
            return None;
        }
        let Node::List(sessions) = root.fields.get("sessions")? else {
            return None;
        };
        let sessions = sessions
            .iter()
            .map(Session::from_node)
            .collect::<Option<Vec<_>>>()?;
        Some(Self { sessions })
    }

    /// The schema-version-1 root node.
    pub(crate) fn to_node(&self) -> Node {
        let sessions = self.sessions.iter().map(Session::to_node).collect();
        object("workspace", [("sessions", Node::List(sessions))])
    }

    pub(crate) fn session(&self, id: &str) -> Option<usize> {
        self.sessions.iter().position(|session| session.id == id)
    }

    pub(crate) fn tab(&self, id: &str) -> Option<TabAt> {
        self.sessions.iter().enumerate().find_map(|(s, session)| {
            let t = session.tabs.iter().position(|tab| tab.id == id)?;
            Some((s, t))
        })
    }

    pub(crate) fn placement(&self, id: &str) -> Option<PlacementAt> {
        self.sessions.iter().enumerate().find_map(|(s, session)| {
            session.tabs.iter().enumerate().find_map(|(t, tab)| {
                let p = tab.placements.iter().position(|place| place.id == id)?;
                Some((s, t, p))
            })
        })
    }

    pub(crate) fn tab_at(&self, (s, t): TabAt) -> Option<&Tab> {
        self.sessions.get(s)?.tabs.get(t)
    }

    pub(crate) fn tab_at_mut(&mut self, (s, t): TabAt) -> Option<&mut Tab> {
        self.sessions.get_mut(s)?.tabs.get_mut(t)
    }

    /// Whether any placement of the workspace attaches `instance`.
    pub(crate) fn attaches(&self, instance: &str) -> bool {
        self.sessions
            .iter()
            .flat_map(|session| &session.tabs)
            .flat_map(|tab| &tab.placements)
            .any(|placement| placement.instance == instance)
    }

    /// Whether any session of the workspace references `project` (PJ-53).
    pub(crate) fn has_project_session(&self, project: &str) -> bool {
        self.sessions
            .iter()
            .any(|session| session.project == project)
    }
}

impl Session {
    fn from_node(node: &Node) -> Option<Self> {
        let Node::Object(object) = node else {
            return None;
        };
        let Node::List(tabs) = object.fields.get("tabs")? else {
            return None;
        };
        Some(Self {
            id: string_field(object, "id")?,
            project: string_field(object, "project")?,
            title: string_field(object, "title")?,
            tabs: tabs
                .iter()
                .map(Tab::from_node)
                .collect::<Option<Vec<_>>>()?,
        })
    }

    pub(crate) fn to_node(&self) -> Node {
        let tabs = self.tabs.iter().map(Tab::to_node).collect();
        object(
            "session",
            [
                ("id", Node::string(&self.id)),
                ("project", Node::string(&self.project)),
                ("title", Node::string(&self.title)),
                ("tabs", Node::List(tabs)),
            ],
        )
    }
}

impl Tab {
    fn from_node(node: &Node) -> Option<Self> {
        let Node::Object(object) = node else {
            return None;
        };
        let Node::List(placements) = object.fields.get("placements")? else {
            return None;
        };
        Some(Self {
            id: string_field(object, "id")?,
            title: string_field(object, "title")?,
            placements: placements
                .iter()
                .map(Placement::from_node)
                .collect::<Option<Vec<_>>>()?,
        })
    }

    pub(crate) fn to_node(&self) -> Node {
        let placements = self.placements.iter().map(Placement::to_node).collect();
        object(
            "tab",
            [
                ("id", Node::string(&self.id)),
                ("title", Node::string(&self.title)),
                ("placements", Node::List(placements)),
            ],
        )
    }
}

impl Placement {
    fn from_node(node: &Node) -> Option<Self> {
        let Node::Object(object) = node else {
            return None;
        };
        Some(Self {
            id: string_field(object, "id")?,
            instance: string_field(object, "instance")?,
        })
    }

    pub(crate) fn to_node(&self) -> Node {
        object(
            "placement",
            [
                ("id", Node::string(&self.id)),
                ("instance", Node::string(&self.instance)),
                ("surface", Node::string(MAIN_SURFACE)),
            ],
        )
    }
}

fn string_field(object: &ObjectNode, name: &str) -> Option<String> {
    match object.fields.get(name) {
        Some(Node::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn object<const N: usize>(type_name: &str, fields: [(&str, Node); N]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .into_iter()
            .map(|(name, node)| (name.to_owned(), node))
            .collect::<BTreeMap<_, _>>(),
    })
}
