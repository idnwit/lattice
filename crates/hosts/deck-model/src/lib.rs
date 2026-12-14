#![doc = include_str!("../README.md")]

mod add_worker;
mod error;
mod extract;
mod frame;
mod input;
mod link;
mod model;
mod notice;
mod projects;
mod surface;
mod types;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_add_worker;
#[cfg(test)]
mod tests_compose;
#[cfg(test)]
mod tests_projects;

pub use add_worker::{AddWorkerDialogFrame, AddWorkerFrame, AddWorkerResultFrame};
pub use error::{DeckInputError, DeckModelError};
pub use frame::{
    ExtensionFragment, PlacementContent, PlacementFrame, SessionFrame, ShellFrame, TabFrame,
    TitleBarFrame, WorkerRailEntry, WorkspaceFrame,
};
pub use input::{ChromeInput, InputRoute, ShellInput, ViewerInput};
pub use link::{LinkMark, LinkPath, LinkState, PaneStaleness};
pub use model::{DeckModel, ViewTreeApply};
pub use notice::{InputNotice, NoticeKind};
pub use projects::{
    KnownProjectRow, ProjectTree, ProjectTreeRow, ProjectTreeSession, UnknownProjectRow,
};
pub use types::{RenderScope, ShellSurface, WorkerConfig, WorkerId};
