use std::fmt;

use lattice_workspace::InstanceId;

use crate::link::LinkState;

/// Maximum bytes of the harness-local worker id spelling.
pub(crate) const MAX_WORKER_ID_BYTES: usize = 64;

/// Validated opaque worker key used by the device-local shell model.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkerId(String);

impl WorkerId {
    /// Builds a worker id, or `None` when empty or over the local bound.
    pub fn new(value: &str) -> Option<Self> {
        (!value.is_empty() && value.len() <= MAX_WORKER_ID_BYTES).then(|| Self(value.to_owned()))
    }

    /// The worker id spelling.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for WorkerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Static worker metadata and link presentation state known to the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerConfig {
    id: WorkerId,
    title: String,
    link: LinkState,
}

impl WorkerConfig {
    /// Builds worker chrome metadata.
    pub fn new(id: WorkerId, title: impl Into<String>, link: LinkState) -> Self {
        Self {
            id,
            title: title.into(),
            link,
        }
    }

    /// Worker key.
    pub(crate) fn id(&self) -> &WorkerId {
        &self.id
    }

    /// Display title.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// Link state.
    pub(crate) fn link(&self) -> &LinkState {
        &self.link
    }

    /// Replaces the link state without touching any other worker state.
    pub(crate) fn set_link(&mut self, link: LinkState) {
        self.link = link;
    }
}

/// Instance mode vocabulary of the instance-directory schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstanceMode {
    /// Main-pane instance.
    Pane,
    /// Project-bound instance.
    Project,
    /// Worker-wide instance.
    Worker,
}

/// Lifecycle phase vocabulary of the instance-directory schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstancePhase {
    /// Starting.
    Starting,
    /// Running.
    Running,
    /// Running with degraded behavior.
    Degraded,
    /// Failed.
    Failed,
    /// Closing.
    Closing,
}

impl InstancePhase {
    /// Whether FC-14 treats the phase as live.
    pub(crate) fn live(self) -> bool {
        matches!(self, Self::Running | Self::Degraded)
    }
}

/// Validated metadata of one `/instances` record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstanceRecord {
    app: String,
    mode: InstanceMode,
    project: Option<InstanceId>,
    phase: InstancePhase,
    extension_points: Vec<String>,
}

impl InstanceRecord {
    pub(crate) fn new(
        app: String,
        mode: InstanceMode,
        project: Option<InstanceId>,
        phase: InstancePhase,
        extension_points: Vec<String>,
    ) -> Self {
        Self {
            app,
            mode,
            project,
            phase,
            extension_points,
        }
    }

    /// Application id.
    pub(crate) fn app(&self) -> &str {
        &self.app
    }

    /// Instance mode.
    pub(crate) fn mode(&self) -> InstanceMode {
        self.mode
    }

    /// Project binding.
    pub(crate) fn project(&self) -> Option<&InstanceId> {
        self.project.as_ref()
    }

    /// Lifecycle phase.
    pub(crate) fn phase(&self) -> InstancePhase {
        self.phase
    }

    /// Sorted declared extension-point names.
    pub(crate) fn extension_points(&self) -> &[String] {
        &self.extension_points
    }
}

/// Device-local focus context of one worker.
///
/// It stores only the focused placement and instance; the focused project is
/// the selected session's project (FU-20), derived at query time so a session
/// switch is never stale.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FocusContext {
    placement: Option<String>,
    instance: Option<InstanceId>,
}

impl FocusContext {
    /// Builds a context focused on one placement and its instance.
    pub(crate) fn new(placement: Option<String>, instance: Option<InstanceId>) -> Self {
        Self {
            placement,
            instance,
        }
    }

    /// Focused placement id (WS-27).
    pub(crate) fn placement(&self) -> Option<&str> {
        self.placement.as_deref()
    }

    /// Focused instance.
    pub(crate) fn instance(&self) -> Option<&InstanceId> {
        self.instance.as_ref()
    }
}

/// Deck-local `RenderEnv` facts of one instance besides its own identity
/// (FC-9): its project binding and its worker's focus context.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderScope {
    project: Option<InstanceId>,
    focused_instance: Option<InstanceId>,
    focused_project: Option<InstanceId>,
}

impl RenderScope {
    pub(crate) fn new(
        project: Option<InstanceId>,
        focused_instance: Option<InstanceId>,
        focused_project: Option<InstanceId>,
    ) -> Self {
        Self {
            project,
            focused_instance,
            focused_project,
        }
    }

    /// Project binding of the rendered instance, from its directory record.
    pub fn project(&self) -> Option<&InstanceId> {
        self.project.as_ref()
    }

    /// Focus-context instance of the worker (FC-3).
    pub fn focused_instance(&self) -> Option<&InstanceId> {
        self.focused_instance.as_ref()
    }

    /// Project binding of the focus-context instance (FC-4).
    pub fn focused_project(&self) -> Option<&InstanceId> {
        self.focused_project.as_ref()
    }
}

/// A rendered shell surface in the v1 registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellSurface {
    /// Main workspace surface.
    Main,
    /// Tools panel surface.
    Tools,
    /// Worker panel surface.
    WorkerPanel,
    /// Deck status-bar surface.
    StatusBar,
    /// System-tray surface.
    Tray,
}
