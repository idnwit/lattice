//! `/instances` directory projection helpers.

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};

use crate::slot::InstanceShape;

/// Lifecycle phase projected into one directory record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InstancePhase {
    /// Package loading or runner start is in progress.
    Starting,
    /// The runner is live.
    Running,
    /// The runner is live but impaired.
    Degraded,
    /// No live runner remains: the failure budget is exhausted or a host-side
    /// failure prevented recovery.
    Failed,
    /// Termination is waiting for process exit.
    Closing,
}

impl InstancePhase {
    /// Exact schema-version-1 string of this phase.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Degraded => "degraded",
            Self::Failed => "failed",
            Self::Closing => "closing",
        }
    }
}

/// Constructs the valid v1 directory record used by this focused host.
///
/// The minimal internal start API has no mode, project, params, or extension
/// point inputs. Its honest v1 projection is therefore mode `worker`, no
/// optional `project`, empty `params`, and an empty sorted extension-point
/// list.
pub fn worker_instance_record(app_id: &str, package_id: &str, phase: InstancePhase) -> Node {
    instance_record(
        app_id,
        package_id,
        &InstanceShape::unreconciled_worker(),
        phase,
    )
}

/// Constructs the v1 directory record of one instance shape.
///
/// `params` stays empty (ID-30), `project` appears only when bound
/// (ID-23), and extension points come sorted from the manifest (EX-19).
pub(crate) fn instance_record(
    app_id: &str,
    package_id: &str,
    shape: &InstanceShape,
    phase: InstancePhase,
) -> Node {
    let points = shape
        .extension_points
        .iter()
        .map(|point| Node::string(point.as_str()))
        .collect();
    let mut fields = BTreeMap::from([
        ("app".to_owned(), Node::string(app_id)),
        ("package".to_owned(), Node::string(package_id)),
        ("mode".to_owned(), Node::string(shape.mode.as_str())),
        ("phase".to_owned(), Node::string(phase.as_str())),
        ("params".to_owned(), Node::string("")),
        ("extension_points".to_owned(), Node::List(points)),
    ]);
    if let Some(project) = &shape.project {
        fields.insert("project".to_owned(), Node::string(project.as_str()));
    }
    Node::Object(ObjectNode {
        type_name: "instance".to_owned(),
        fields,
    })
}
