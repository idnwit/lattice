use std::collections::BTreeMap;

use lattice_sync_state::Node;
use lattice_workspace::{
    InstanceId, validate_instance_directory_v1, validate_projects_v1, validate_workspace_v1,
};

use crate::error::DeckModelError;
use crate::types::{InstanceMode, InstancePhase, InstanceRecord};

/// Concrete workspace facts extracted from a validated schema-v1 snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkspaceData {
    pub(crate) sessions: Vec<SessionData>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionData {
    pub(crate) id: String,
    pub(crate) project: String,
    pub(crate) title: String,
    pub(crate) tabs: Vec<TabData>,
}

/// Concrete project record extracted from a validated schema-v1 snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectData {
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) created: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabData {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) placements: Vec<PlacementData>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlacementData {
    pub(crate) id: String,
    pub(crate) instance: InstanceId,
}

fn string(node: &Node) -> Option<&str> {
    match node {
        Node::String(value) => Some(value),
        _ => None,
    }
}

fn list(node: &Node) -> Option<&[Node]> {
    match node {
        Node::List(values) => Some(values),
        _ => None,
    }
}

fn number(node: &Node) -> Option<f64> {
    match node {
        Node::Number(value) => Some(value.get()),
        _ => None,
    }
}

fn field<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    match node {
        Node::Object(object) => object.fields.get(name),
        _ => None,
    }
}

fn string_field<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    field(node, name).and_then(string)
}

fn list_field<'a>(node: &'a Node, name: &str) -> Option<&'a [Node]> {
    field(node, name).and_then(list)
}

fn number_field(node: &Node, name: &str) -> Option<f64> {
    field(node, name).and_then(number)
}

/// Validates and extracts the workspace snapshot. Invalid input changes nothing.
pub(crate) fn extract_workspace(root: &Node) -> Result<WorkspaceData, DeckModelError> {
    if !validate_workspace_v1(root) {
        return Err(DeckModelError::InvalidWorkspaceSnapshot);
    }
    let sessions = list_field(root, "sessions").ok_or(DeckModelError::InvalidWorkspaceSnapshot)?;
    sessions
        .iter()
        .map(extract_session)
        .collect::<Result<Vec<_>, _>>()
        .map(|sessions| WorkspaceData { sessions })
}

fn extract_session(node: &Node) -> Result<SessionData, DeckModelError> {
    let error = DeckModelError::InvalidWorkspaceSnapshot;
    let id = string_field(node, "id").ok_or(error.clone())?.to_owned();
    let project = string_field(node, "project")
        .ok_or(error.clone())?
        .to_owned();
    let title = string_field(node, "title").ok_or(error.clone())?.to_owned();
    let tabs = list_field(node, "tabs")
        .ok_or(error.clone())?
        .iter()
        .map(extract_tab)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(SessionData {
        id,
        project,
        title,
        tabs,
    })
}

fn extract_tab(node: &Node) -> Result<TabData, DeckModelError> {
    let error = DeckModelError::InvalidWorkspaceSnapshot;
    let id = string_field(node, "id").ok_or(error.clone())?.to_owned();
    let title = string_field(node, "title").ok_or(error.clone())?.to_owned();
    let placements = list_field(node, "placements")
        .ok_or(error.clone())?
        .iter()
        .map(extract_placement)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TabData {
        id,
        title,
        placements,
    })
}

fn extract_placement(node: &Node) -> Result<PlacementData, DeckModelError> {
    let error = DeckModelError::InvalidWorkspaceSnapshot;
    let id = string_field(node, "id").ok_or(error.clone())?.to_owned();
    let instance = string_field(node, "instance")
        .and_then(InstanceId::new)
        .ok_or(error)?;
    Ok(PlacementData { id, instance })
}

/// Validates and extracts every `/projects` record. Invalid input changes nothing.
pub(crate) fn extract_projects(
    root: &Node,
) -> Result<BTreeMap<String, ProjectData>, DeckModelError> {
    if !validate_projects_v1(root) {
        return Err(DeckModelError::InvalidProjectsSnapshot);
    }
    let Node::Map(entries) = root else {
        return Err(DeckModelError::InvalidProjectsSnapshot);
    };
    entries
        .iter()
        .map(|(id, node)| extract_project(node).map(|record| (id.clone(), record)))
        .collect()
}

fn extract_project(node: &Node) -> Result<ProjectData, DeckModelError> {
    let error = DeckModelError::InvalidProjectsSnapshot;
    let name = string_field(node, "name").ok_or(error.clone())?.to_owned();
    let folder = string_field(node, "folder")
        .ok_or(error.clone())?
        .to_owned();
    let created = number_field(node, "created").ok_or(error.clone())?;
    if !created.is_finite()
        || created.fract() != 0.0
        || created < 1.0
        || created > f64::powi(2.0, 53)
    {
        return Err(error);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the validator and the check above restrict created to integral 1..=2^53"
    )]
    let created = created as u64;
    Ok(ProjectData {
        name,
        folder,
        created,
    })
}

/// Validates and extracts every instance-directory record.
pub(crate) fn extract_directory(
    root: &Node,
) -> Result<BTreeMap<InstanceId, InstanceRecord>, DeckModelError> {
    if !validate_instance_directory_v1(root) {
        return Err(DeckModelError::InvalidDirectorySnapshot);
    }
    let Node::Map(entries) = root else {
        return Err(DeckModelError::InvalidDirectorySnapshot);
    };
    entries
        .iter()
        .map(|(id, node)| {
            let id = InstanceId::new(id).ok_or(DeckModelError::InvalidDirectorySnapshot)?;
            extract_record(node).map(|record| (id, record))
        })
        .collect()
}

fn extract_record(node: &Node) -> Result<InstanceRecord, DeckModelError> {
    let error = DeckModelError::InvalidDirectorySnapshot;
    let app = string_field(node, "app").ok_or(error.clone())?.to_owned();
    let _package = string_field(node, "package")
        .ok_or(error.clone())?
        .to_owned();
    let mode = parse_mode(string_field(node, "mode").ok_or(error.clone())?)?;
    let phase = parse_phase(string_field(node, "phase").ok_or(error.clone())?)?;
    let project = match field(node, "project") {
        Some(project) => Some(
            string(project)
                .and_then(InstanceId::new)
                .ok_or(error.clone())?,
        ),
        None => None,
    };
    let extension_points = list_field(node, "extension_points")
        .ok_or(error.clone())?
        .iter()
        .map(|point| {
            string(point)
                .map(str::to_owned)
                .ok_or(DeckModelError::InvalidDirectorySnapshot)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(InstanceRecord::new(
        app,
        mode,
        project,
        phase,
        extension_points,
    ))
}

fn parse_mode(value: &str) -> Result<InstanceMode, DeckModelError> {
    match value {
        "pane" => Ok(InstanceMode::Pane),
        "project" => Ok(InstanceMode::Project),
        "worker" => Ok(InstanceMode::Worker),
        _ => Err(DeckModelError::InvalidDirectorySnapshot),
    }
}

fn parse_phase(value: &str) -> Result<InstancePhase, DeckModelError> {
    match value {
        "starting" => Ok(InstancePhase::Starting),
        "running" => Ok(InstancePhase::Running),
        "degraded" => Ok(InstancePhase::Degraded),
        "failed" => Ok(InstancePhase::Failed),
        "closing" => Ok(InstancePhase::Closing),
        _ => Err(DeckModelError::InvalidDirectorySnapshot),
    }
}
