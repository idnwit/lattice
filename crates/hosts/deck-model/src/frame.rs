use lattice_view_tree::ViewNode;
use lattice_workspace::InstanceId;

use crate::notice::InputNotice;
use crate::types::{LinkState, WorkerId};

/// Title-bar projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarFrame {
    worker_title: String,
    link: LinkState,
}

impl TitleBarFrame {
    pub(crate) fn new(worker_title: String, link: LinkState) -> Self {
        Self { worker_title, link }
    }

    /// Active worker display title, empty when no worker exists.
    pub fn worker_title(&self) -> &str {
        &self.worker_title
    }

    /// Active worker link state, offline when no worker exists.
    pub fn link(&self) -> LinkState {
        self.link
    }
}

/// One worker-rail entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerRailEntry {
    id: WorkerId,
    title: String,
    link: LinkState,
    active: bool,
}

impl WorkerRailEntry {
    pub(crate) fn new(id: WorkerId, title: String, link: LinkState, active: bool) -> Self {
        Self {
            id,
            title,
            link,
            active,
        }
    }

    /// Worker key.
    pub fn id(&self) -> &WorkerId {
        &self.id
    }

    /// Display title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Link state.
    pub fn link(&self) -> LinkState {
        self.link
    }

    /// Whether this is the active worker.
    pub fn active(&self) -> bool {
        self.active
    }
}

/// One app-contributed extension fragment already filtered by focus eligibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionFragment {
    instance: InstanceId,
    app: String,
    nodes: Vec<ViewNode>,
    notice: Option<InputNotice>,
}

impl ExtensionFragment {
    pub(crate) fn new(
        instance: InstanceId,
        app: String,
        nodes: Vec<ViewNode>,
        notice: Option<InputNotice>,
    ) -> Self {
        Self {
            instance,
            app,
            nodes,
            notice,
        }
    }

    /// Not-delivered input notice of this instance, if any.
    pub fn notice(&self) -> Option<&InputNotice> {
        self.notice.as_ref()
    }

    /// Instance whose viewer produced the fragment.
    pub fn instance(&self) -> &InstanceId {
        &self.instance
    }

    /// Application id resolved through the directory.
    pub fn app(&self) -> &str {
        &self.app
    }

    /// Projected nodes of exactly this surface, in tree order.
    pub fn nodes(&self) -> &[ViewNode] {
        &self.nodes
    }
}

/// Renderable content state of one workspace placement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlacementContent {
    /// No accepted tree exists; VE-11 treats the viewer as an empty tree.
    Empty,
    /// The placement references no live directory record.
    AbsentInstance,
    /// The directory record exists and is failed.
    FailedInstance {
        /// Application id resolved through the directory.
        app: String,
    },
    /// The latest compatible-gate result is an unaccepted vocabulary version.
    Incompatible {
        /// Declared unaccepted version.
        vocabulary_version: u32,
    },
    /// Accepted main-surface nodes in tree order.
    Ready {
        /// Application id resolved through the directory.
        app: String,
        /// Projected main-surface nodes.
        nodes: Vec<ViewNode>,
    },
}

/// One placement row in the flat v1 layout model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementFrame {
    id: String,
    instance: InstanceId,
    content: PlacementContent,
    notice: Option<InputNotice>,
}

impl PlacementFrame {
    pub(crate) fn new(
        id: String,
        instance: InstanceId,
        content: PlacementContent,
        notice: Option<InputNotice>,
    ) -> Self {
        Self {
            id,
            instance,
            content,
            notice,
        }
    }

    /// Not-delivered input notice of the referenced instance, if any.
    pub fn notice(&self) -> Option<&InputNotice> {
        self.notice.as_ref()
    }

    /// Worker-allocated placement id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Referenced instance id.
    pub fn instance(&self) -> &InstanceId {
        &self.instance
    }

    /// Projected content state.
    pub fn content(&self) -> &PlacementContent {
        &self.content
    }
}

/// One workspace tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabFrame {
    id: String,
    title: String,
    placements: Vec<PlacementFrame>,
}

impl TabFrame {
    pub(crate) fn new(id: String, title: String, placements: Vec<PlacementFrame>) -> Self {
        Self {
            id,
            title,
            placements,
        }
    }

    /// Tab id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Display title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Ordered flat placements.
    pub fn placements(&self) -> &[PlacementFrame] {
        &self.placements
    }
}

/// One workspace session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFrame {
    id: String,
    title: String,
    tabs: Vec<TabFrame>,
}

impl SessionFrame {
    pub(crate) fn new(id: String, title: String, tabs: Vec<TabFrame>) -> Self {
        Self { id, title, tabs }
    }

    /// Session id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Display title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Ordered tabs.
    pub fn tabs(&self) -> &[TabFrame] {
        &self.tabs
    }
}

/// Workspace projection for the active worker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceFrame {
    sessions: Vec<SessionFrame>,
}

impl WorkspaceFrame {
    pub(crate) fn new(sessions: Vec<SessionFrame>) -> Self {
        Self { sessions }
    }

    /// Ordered sessions.
    pub fn sessions(&self) -> &[SessionFrame] {
        &self.sessions
    }
}

/// Complete minimal desktop shell frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellFrame {
    title_bar: TitleBarFrame,
    workers: Vec<WorkerRailEntry>,
    worker_panel: Vec<ExtensionFragment>,
    workspace: WorkspaceFrame,
    tools_panel: Vec<ExtensionFragment>,
    status_bar: Vec<ExtensionFragment>,
}

impl ShellFrame {
    pub(crate) fn new(
        title_bar: TitleBarFrame,
        workers: Vec<WorkerRailEntry>,
        worker_panel: Vec<ExtensionFragment>,
        workspace: WorkspaceFrame,
        tools_panel: Vec<ExtensionFragment>,
        status_bar: Vec<ExtensionFragment>,
    ) -> Self {
        Self {
            title_bar,
            workers,
            worker_panel,
            workspace,
            tools_panel,
            status_bar,
        }
    }

    /// Title-bar projection.
    pub fn title_bar(&self) -> &TitleBarFrame {
        &self.title_bar
    }

    /// Ordered worker-rail entries.
    pub fn workers(&self) -> &[WorkerRailEntry] {
        &self.workers
    }

    /// Eligible worker-panel fragments.
    pub fn worker_panel(&self) -> &[ExtensionFragment] {
        &self.worker_panel
    }

    /// Active workspace projection.
    pub fn workspace(&self) -> &WorkspaceFrame {
        &self.workspace
    }

    /// Eligible tools-panel fragments.
    pub fn tools_panel(&self) -> &[ExtensionFragment] {
        &self.tools_panel
    }

    /// Eligible status-bar fragments.
    pub fn status_bar(&self) -> &[ExtensionFragment] {
        &self.status_bar
    }
}
