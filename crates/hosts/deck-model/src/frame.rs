use lattice_view_tree::ViewNode;
use lattice_workspace::InstanceId;

use crate::add_worker::AddWorkerFrame;
use crate::link::{LinkState, PaneStaleness};
use crate::notice::InputNotice;
use crate::types::WorkerId;

/// Title-bar projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarFrame {
    worker_title: String,
    link: Option<LinkState>,
}

impl TitleBarFrame {
    pub(crate) fn new(worker_title: String, link: Option<LinkState>) -> Self {
        Self { worker_title, link }
    }

    /// Active worker display title, empty when no worker exists.
    pub fn worker_title(&self) -> &str {
        &self.worker_title
    }

    /// Active worker link state, `None` when no worker exists.
    pub fn link(&self) -> Option<&LinkState> {
        self.link.as_ref()
    }

    /// FB status-bar copy of the active worker, `None` when no worker exists.
    pub fn status_copy(&self) -> Option<String> {
        self.link
            .as_ref()
            .map(|link| link.status_copy(&self.worker_title))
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
    pub fn link(&self) -> &LinkState {
        &self.link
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
    /// The directory record exists and is failed; its last accepted
    /// main-surface content stays visible (WS-35, WS-42).
    FailedInstance {
        /// Application id resolved through the directory.
        app: String,
        /// Last accepted main-surface nodes; empty when none exist or the
        /// last tree was incompatible.
        nodes: Vec<ViewNode>,
        /// Unaccepted version of the last tree, whose placeholder stays (WS-43).
        incompatible: Option<u32>,
    },
    /// The latest compatible-gate result is an unaccepted vocabulary version.
    Incompatible {
        /// Declared unaccepted version.
        vocabulary_version: u32,
    },
    /// No usable viewer: this deck has none for the instance's application
    /// (PP-48), or its viewer failed `load` or trapped in `render` (WR-49).
    /// The instance itself may still be live; directory failure is
    /// [`Self::FailedInstance`].
    Unavailable {
        /// Application id resolved through the directory.
        app: String,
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
    focused: bool,
    link: LinkState,
}

impl PlacementFrame {
    pub(crate) fn new(
        id: String,
        instance: InstanceId,
        content: PlacementContent,
        notice: Option<InputNotice>,
        focused: bool,
        link: LinkState,
    ) -> Self {
        Self {
            id,
            instance,
            content,
            notice,
            focused,
            link,
        }
    }

    /// Whether this placement holds the device-local pane focus (WS-27, WS-29).
    pub fn focused(&self) -> bool {
        self.focused
    }

    /// Link state of the worker that owns this placement (WS-13).
    pub fn link(&self) -> &LinkState {
        &self.link
    }

    /// Stale treatment of this placement's content (WS-32, WS-33, WS-45).
    pub fn staleness(&self) -> PaneStaleness {
        self.link.staleness()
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
    add_worker: AddWorkerFrame,
}

impl ShellFrame {
    pub(crate) fn new(
        title_bar: TitleBarFrame,
        workers: Vec<WorkerRailEntry>,
        worker_panel: Vec<ExtensionFragment>,
        workspace: WorkspaceFrame,
        tools_panel: Vec<ExtensionFragment>,
        status_bar: Vec<ExtensionFragment>,
        add_worker: AddWorkerFrame,
    ) -> Self {
        Self {
            title_bar,
            workers,
            worker_panel,
            workspace,
            tools_panel,
            status_bar,
            add_worker,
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

    /// Add-worker surface projection.
    pub fn add_worker(&self) -> &AddWorkerFrame {
        &self.add_worker
    }
}
