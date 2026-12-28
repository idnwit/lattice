use lattice_view_tree::ViewNode;
use lattice_workspace::InstanceId;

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

/// Latest usage of one mount reported by `dev.lattice.stats`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskTelemetry {
    mount: String,
    used_bp: Option<u16>,
}

impl DiskTelemetry {
    /// One mount with its used share in basis points, `None` when missing.
    pub const fn new(mount: String, used_bp: Option<u16>) -> Self {
        Self { mount, used_bp }
    }

    /// Mount path.
    pub fn mount(&self) -> &str {
        &self.mount
    }

    /// Used share (`used / total`) in hundredths of a percent (`0..=10000`).
    pub const fn used_bp(&self) -> Option<u16> {
        self.used_bp
    }
}

/// Latest host CPU, memory, and disk utilization reported by `dev.lattice.stats`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerTelemetry {
    cpu_bp: Option<u16>,
    mem_bp: Option<u16>,
    disks: Vec<DiskTelemetry>,
    disks_truncated: bool,
}

impl WorkerTelemetry {
    /// Telemetry with no readings yet (rendered as `—`, never `0%`).
    pub const fn empty() -> Self {
        Self {
            cpu_bp: None,
            mem_bp: None,
            disks: Vec::new(),
            disks_truncated: false,
        }
    }

    /// Constructs telemetry with basis-point values (`0..=10000`).
    pub const fn new(cpu_bp: Option<u16>, mem_bp: Option<u16>) -> Self {
        Self {
            cpu_bp,
            mem_bp,
            disks: Vec::new(),
            disks_truncated: false,
        }
    }

    /// Adds the mounts of the sample, in `mounts` order (WSTAT-26).
    #[must_use]
    pub fn with_disks(self, disks: Vec<DiskTelemetry>, disks_truncated: bool) -> Self {
        Self {
            disks,
            disks_truncated,
            ..self
        }
    }

    /// Mean CPU busy share in hundredths of a percent (`0..=10000`).
    pub const fn cpu_bp(&self) -> Option<u16> {
        self.cpu_bp
    }

    /// Memory used share (`used / total`) in hundredths of a percent (`0..=10000`).
    pub const fn mem_bp(&self) -> Option<u16> {
        self.mem_bp
    }

    /// Used share of the `/` mount, `None` when it is missing or not reported.
    pub fn root_disk_bp(&self) -> Option<u16> {
        self.disks
            .iter()
            .find(|disk| disk.mount == "/")
            .and_then(DiskTelemetry::used_bp)
    }

    /// Every reported mount, in `mounts` order.
    pub fn disks(&self) -> &[DiskTelemetry] {
        &self.disks
    }

    /// Whether the worker skipped mounts past its cap.
    pub const fn disks_truncated(&self) -> bool {
        self.disks_truncated
    }
}

/// One worker-rail entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerRailEntry {
    id: WorkerId,
    title: String,
    link: LinkState,
    active: bool,
    telemetry: WorkerTelemetry,
}

impl WorkerRailEntry {
    pub(crate) fn new(
        id: WorkerId,
        title: String,
        link: LinkState,
        active: bool,
        telemetry: WorkerTelemetry,
    ) -> Self {
        Self {
            id,
            title,
            link,
            active,
            telemetry,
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

    /// Latest telemetry from `dev.lattice.stats`.
    pub fn telemetry(&self) -> &WorkerTelemetry {
        &self.telemetry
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
    active: bool,
    elsewhere: bool,
}

impl TabFrame {
    pub(crate) fn new(
        id: String,
        title: String,
        placements: Vec<PlacementFrame>,
        active: bool,
        elsewhere: bool,
    ) -> Self {
        Self {
            id,
            title,
            placements,
            active,
            elsewhere,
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

    /// Whether this tab is the device-local active tab of its selected
    /// session (PS-50..PS-55).
    pub fn active(&self) -> bool {
        self.active
    }

    /// Whether another window shows this tab, so this one shows its
    /// placeholder (WN-8).
    pub fn elsewhere(&self) -> bool {
        self.elsewhere
    }
}

/// One workspace session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFrame {
    id: String,
    title: String,
    tabs: Vec<TabFrame>,
    selected: bool,
    elsewhere: bool,
}

impl SessionFrame {
    pub(crate) fn new(
        id: String,
        title: String,
        tabs: Vec<TabFrame>,
        selected: bool,
        elsewhere: bool,
    ) -> Self {
        Self {
            id,
            title,
            tabs,
            selected,
            elsewhere,
        }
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

    /// Whether this is the device-local selected session of the active
    /// worker (PS-16, PS-50).
    pub fn selected(&self) -> bool {
        self.selected
    }

    /// Whether another window shows this session, so this one shows its
    /// placeholder (WN-8).
    pub fn elsewhere(&self) -> bool {
        self.elsewhere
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

    /// The selected session, if the active worker has one.
    pub fn selected_session(&self) -> Option<&SessionFrame> {
        self.sessions.iter().find(|session| session.selected())
    }

    /// The selected session's active tab, if it has one.
    pub fn active_tab(&self) -> Option<&TabFrame> {
        self.selected_session()?
            .tabs()
            .iter()
            .find(|tab| tab.active())
    }
}
