//! Sans-IO instance reconciliation of IM-15 through IM-27.
//!
//! Pure functions map desired packages, the worker project set, and the
//! actual instance set to an ordered list of [`HostAction`]s. They own no
//! runner, stream, clock, or randomness: pane-mode ids come from injected
//! random bytes, and the host applies every action.

mod iid;
mod plan;

use std::collections::BTreeMap;

use lattice_app_package::{InstanceMode, Manifest, PackageId, select};
use lattice_workspace::{InstanceId, is_valid_id_encoding};

use crate::directory::InstancePhase;

pub use iid::{pane_iid, scoped_iid};
pub use plan::{plan, plan_create, plan_last_placement_closed};

/// A project identifier `prj` in the ID-25 encoding.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectId(String);

impl ProjectId {
    /// Builds a project id from its wire encoding, or `None` when the
    /// encoding is invalid per ID-25.
    pub fn new(encoding: &str) -> Option<Self> {
        is_valid_id_encoding(encoding).then(|| Self(encoding.to_owned()))
    }

    /// The wire encoding: 32 lowercase hexadecimal characters.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The 16 raw bytes the encoding names (ID-25).
    pub(crate) fn to_bytes(&self) -> [u8; 16] {
        let mut bytes = [0_u8; 16];
        let (pairs, _) = self.0.as_bytes().as_chunks::<2>();
        for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
            *byte = (hex_value(*high) << 4) | hex_value(*low);
        }
        bytes
    }
}

/// The value of one lowercase hexadecimal digit; construction validated it.
const fn hex_value(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=b'f' => digit - b'a' + 10,
        _ => 0,
    }
}

/// The selected package of one desired application id (PP-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesiredApp {
    /// Selected package identifier.
    pub package: PackageId,
    /// Instance mode of the selected manifest.
    pub mode: InstanceMode,
}

/// Selected packages keyed by application id.
pub type Desired = BTreeMap<String, DesiredApp>;

/// Runs PP-17 selection over desired candidates and keeps each mode.
pub fn desired<'a, I>(candidates: I) -> Desired
where
    I: IntoIterator<Item = (PackageId, &'a Manifest)>,
{
    let manifests: Vec<(PackageId, &Manifest)> = candidates.into_iter().collect();
    let selected = select(manifests.iter().copied());
    manifests
        .iter()
        .filter(|(id, manifest)| selected.get(manifest.id()) == Some(id))
        .map(|(id, manifest)| {
            let app = DesiredApp {
                package: *id,
                mode: manifest.instance_mode(),
            };
            (manifest.id().to_owned(), app)
        })
        .collect()
}

/// One instance the host currently holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActualInstance {
    /// Application id.
    pub app_id: String,
    /// Package the instance runs.
    pub package: PackageId,
    /// Instance mode.
    pub mode: InstanceMode,
    /// Bound project; `None` in worker mode.
    pub project: Option<ProjectId>,
    /// Directory lifecycle phase.
    pub phase: InstancePhase,
}

/// Actual instances keyed by instance id.
pub type Actual = BTreeMap<InstanceId, ActualInstance>;

/// One host action, applied in list order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostAction {
    /// Close the instance: phase `closing`, stream retired, record removed.
    Stop {
        /// Instance to close.
        iid: InstanceId,
        /// Why the instance closes.
        reason: StopReason,
    },
    /// Restart on a replaced package with the same `iid` and a new state
    /// stream incarnation (PP-20, ID-35, ID-37).
    Replace {
        /// Instance to restart.
        iid: InstanceId,
        /// Newly selected package.
        package: PackageId,
    },
    /// Start a new instance with empty create params (IM-21).
    Start {
        /// New instance id.
        iid: InstanceId,
        /// Application id.
        app_id: String,
        /// Selected package.
        package: PackageId,
        /// Instance mode.
        mode: InstanceMode,
        /// Bound project; `None` in worker mode.
        project: Option<ProjectId>,
    },
}

/// Cause of a [`HostAction::Stop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// The scoped desired state ended: no selected package, or the project
    /// scope is gone (IM-25, lifecycle table).
    ScopeEnded,
    /// The project bound by a pane-mode instance was removed.
    ProjectRemoved,
    /// The last placement of a pane-mode instance closed (IM-12).
    LastPlacementClosed,
}

/// Refusal of an explicit pane-mode create, in IR-20 check order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateRefusal {
    /// No selected package for the app (IR-10 `unknown_app`).
    UnknownApp,
    /// The app uses a scoped mode (IR-10 `not_pane_mode`).
    NotPaneMode,
    /// The project is not in the worker's project set (IR-10 `unknown_project`).
    UnknownProject,
    /// The directory holds `IDIR_MAX_INSTANCES` records (IR-10 `limit_reached`).
    LimitReached,
    /// The random id names an existing instance; the caller draws again.
    IidTaken,
}

/// Refusal of an explicit pane-mode close (IR-10, IR-14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseRefusal {
    /// The `iid` violates ID-25 or names no present record (IR-10
    /// `unknown_instance`).
    UnknownInstance,
    /// The instance uses a scoped mode (IR-14 `not_pane_mode`).
    NotPaneMode,
}

#[cfg(test)]
mod tests;
