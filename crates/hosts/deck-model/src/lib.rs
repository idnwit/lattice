#![doc = include_str!("../README.md")]

mod add_worker;
mod app_picker;
mod context_actions;
mod error;
mod extract;
mod frame;
mod input;
mod link;
mod model;
mod notice;
mod project_create;
mod projects;
mod session_create;
mod shell_frame;
mod surface;
mod types;
mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_add_worker;
#[cfg(test)]
mod tests_app_picker;
#[cfg(test)]
mod tests_compose;
#[cfg(test)]
mod tests_context_actions;
#[cfg(test)]
mod tests_project_create;
#[cfg(test)]
mod tests_projects;
#[cfg(test)]
mod tests_sessions;
#[cfg(test)]
mod tests_windows;

pub use add_worker::{AddWorkerDialogFrame, AddWorkerFrame, AddWorkerPhase};
pub use app_picker::{AppPickerDialogFrame, AppPickerEntry, AppPickerFrame, AppPickerTarget};
pub use context_actions::{
    DestructiveConfirmDialogFrame, DestructiveConfirmFrame, DestructiveTarget, RenameDialogFrame,
    RenameFrame, RenameTarget,
};
pub use error::{DeckInputError, DeckModelError};
pub use frame::{
    DiskTelemetry, ExtensionFragment, PlacementContent, PlacementFrame, SessionFrame, TabFrame,
    TitleBarFrame, WorkerRailEntry, WorkerTelemetry, WorkspaceFrame,
};
pub use input::{ChromeInput, InputRoute, ShellInput, ViewerInput};
pub use link::{LinkMark, LinkPath, LinkState, PaneStaleness};
pub use model::{DeckModel, ViewTreeApply};
pub use notice::{InputNotice, NoticeKind};
pub use project_create::{ProjectCreateDialogFrame, ProjectCreateFields, ProjectCreateFrame};
pub use projects::{
    KnownProjectRow, ProjectTree, ProjectTreeRow, ProjectTreeSession, UnknownProjectRow,
};
pub use session_create::SessionCreateFrame;
pub use shell_frame::ShellFrame;
pub use types::{RenderScope, ShellSurface, WorkerConfig, WorkerId};
pub use window::WindowKey;
