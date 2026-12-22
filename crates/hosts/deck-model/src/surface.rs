//! Structural-surface projection and viewer-event validation helpers.

use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use crate::DeckInputError;
use crate::extract::WorkspaceData;
use crate::types::{InstanceMode, InstanceRecord, ShellSurface};
use lattice_view_tree::{ViewTree, Widget, partition_surfaces};

pub(crate) fn find_placement(workspace: &WorkspaceData, placement_id: &str) -> Option<InstanceId> {
    workspace
        .sessions
        .iter()
        .flat_map(|session| &session.tabs)
        .flat_map(|tab| &tab.placements)
        .find(|placement| placement.id == placement_id)
        .map(|placement| placement.instance.clone())
}

pub(crate) fn project_surface(
    tree: &ViewTree,
    surface: ShellSurface,
) -> Result<Vec<lattice_view_tree::ViewNode>, lattice_view_tree::ViewTreeError> {
    let partition = partition_surfaces(tree)?;
    let keys = match surface {
        ShellSurface::Main => partition.main,
        ShellSurface::Tools => partition.tools,
        ShellSurface::WorkerPanel => partition.workerpanel,
        ShellSurface::StatusBar => partition.statusbar,
        ShellSurface::Tray => partition.tray,
    };
    Ok(tree
        .nodes
        .iter()
        .filter(|node| keys.iter().any(|key| key == &node.key))
        .cloned()
        .collect())
}

/// FC eligibility table; absent references never compare equal (FC-16).
pub(crate) fn eligible(
    instance: &InstanceId,
    record: &InstanceRecord,
    focused_instance: Option<&InstanceId>,
    focused_project: Option<&InstanceId>,
) -> bool {
    if !record.phase().live() {
        return false;
    }
    match record.mode() {
        InstanceMode::Worker => true,
        InstanceMode::Project => record.project().is_some() && record.project() == focused_project,
        InstanceMode::Pane => focused_instance == Some(instance),
    }
}

pub(crate) fn declares(record: &InstanceRecord, surface: ShellSurface) -> bool {
    let point = match surface {
        ShellSurface::Main => return true,
        ShellSurface::Tools => "tools",
        ShellSurface::WorkerPanel => "workerpanel",
        ShellSurface::StatusBar => "statusbar",
        ShellSurface::Tray => "tray",
    };
    record
        .extension_points()
        .iter()
        .any(|declared| declared == point)
}

/// Validates one projected extension fragment against the shape constraints of
/// `docs/specs/app_sdk/09-extensions.md` and returns it unchanged when valid.
///
/// Implemented structural rules: exactly one fragment root; EX-13 forbids
/// `Input`, `Terminal`, and host views inside every fragment; `tools` and
/// `workerpanel` admit only `Column`, `Row`, `Text`, `Button`, and `TreeRow`
/// below the root; `statusbar` admits only `Text`, `Button`, and `Row` below the root;
/// `tray` is one root `Column` whose first direct child is the `Text` icon,
/// whose remaining direct children are `Button` menu items, and which nests
/// nothing below them.
///
/// The numeric caps `MAX_STATUSBAR_DEPTH`, `MAX_PANEL_DEPTH`, and
/// `MAX_TRAY_MENU_ITEMS` are not enforced: the spec constants table leaves
/// their values unspecified, so no numeric bound is invented here.
pub(crate) fn valid_fragment(
    nodes: Vec<lattice_view_tree::ViewNode>,
    surface: ShellSurface,
) -> Option<Vec<lattice_view_tree::ViewNode>> {
    if !fragment_has_content(&nodes)
        || nodes.iter().any(|node| {
            matches!(
                node.widget,
                Widget::Input { .. }
                    | Widget::Terminal { .. }
                    | Widget::TerminalView { .. }
                    | Widget::HostView { .. }
            )
        })
    {
        return None;
    }
    let root = fragment_root(&nodes)?;
    let below_root = |node: &&lattice_view_tree::ViewNode| node.key != root.key;
    match surface {
        ShellSurface::Main => {}
        ShellSurface::Tools | ShellSurface::WorkerPanel => {
            if !nodes.iter().filter(below_root).all(|node| {
                matches!(
                    node.widget,
                    Widget::Column { .. }
                        | Widget::Row { .. }
                        | Widget::Text { .. }
                        | Widget::Button { .. }
                        | Widget::TreeRow { .. }
                )
            }) {
                return None;
            }
        }
        ShellSurface::StatusBar => {
            if !nodes.iter().filter(below_root).all(|node| {
                matches!(
                    node.widget,
                    Widget::Row { .. } | Widget::Text { .. } | Widget::Button { .. }
                )
            }) {
                return None;
            }
        }
        ShellSurface::Tray => {
            if !valid_tray_shape(&nodes, root) {
                return None;
            }
        }
    }
    Some(nodes)
}

/// The single fragment root: the unique node whose parent lies outside the
/// fragment. Any other count violates the one-root constraint of every point.
fn fragment_root(nodes: &[lattice_view_tree::ViewNode]) -> Option<&lattice_view_tree::ViewNode> {
    let mut roots = nodes.iter().filter(|node| {
        node.parent
            .as_deref()
            .is_none_or(|parent| !nodes.iter().any(|candidate| candidate.key == parent))
    });
    let root = roots.next()?;
    if roots.next().is_some() {
        None
    } else {
        Some(root)
    }
}

/// EX-12 structural tray shape without the unspecified numeric menu cap:
/// root `Column`, first direct child `Text` icon, remaining direct children
/// `Button`, and no nested nodes below the direct children.
fn valid_tray_shape(
    nodes: &[lattice_view_tree::ViewNode],
    root: &lattice_view_tree::ViewNode,
) -> bool {
    if !matches!(root.widget, Widget::Column { .. }) {
        return false;
    }
    let mut children = nodes
        .iter()
        .filter(|node| node.parent.as_deref() == Some(root.key.as_str()));
    let Some(icon) = children.next() else {
        return false;
    };
    if !matches!(icon.widget, Widget::Text { .. }) {
        return false;
    }
    if !children.all(|node| matches!(node.widget, Widget::Button { .. })) {
        return false;
    }
    // No nested submenus: every node is the root or one of its direct children.
    nodes
        .iter()
        .all(|node| node.key == root.key || node.parent.as_deref() == Some(root.key.as_str()))
}

pub(crate) fn fragment_has_content(nodes: &[lattice_view_tree::ViewNode]) -> bool {
    match nodes {
        [] => false,
        [only] => !matches!(only.widget, Widget::Column { .. } | Widget::Row { .. }),
        _ => true,
    }
}

pub(crate) fn validate_widget_event(
    widget: &Widget,
    event: &InputEvent,
) -> Result<(), DeckInputError> {
    match (widget, event) {
        (Widget::Button { enabled, .. } | Widget::TreeRow { enabled, .. }, InputEvent::Press) => {
            if *enabled {
                Ok(())
            } else {
                Err(DeckInputError::Disabled)
            }
        }
        (Widget::Input { enabled, .. }, InputEvent::Submit { .. }) => {
            if *enabled {
                Ok(())
            } else {
                Err(DeckInputError::Disabled)
            }
        }
        // VT-70: `Press` is the activated scroll indicator.
        (Widget::TerminalView { .. }, InputEvent::Press | InputEvent::MultiPress { .. })
        | (
            Widget::Terminal { .. } | Widget::TerminalView { .. },
            InputEvent::Key { .. }
            | InputEvent::Resize { .. }
            | InputEvent::Paste { .. }
            | InputEvent::Mouse { .. },
        ) => Ok(()),
        (
            Widget::Button { .. } | Widget::Input { .. } | Widget::TreeRow { .. },
            InputEvent::Key { .. }
            | InputEvent::Resize { .. }
            | InputEvent::Paste { .. }
            | InputEvent::Mouse { .. }
            | InputEvent::MultiPress { .. },
        ) => Err(DeckInputError::UnsupportedEvent),
        (
            _,
            InputEvent::Press
            | InputEvent::Submit { .. }
            | InputEvent::Key { .. }
            | InputEvent::Resize { .. }
            | InputEvent::Paste { .. }
            | InputEvent::Mouse { .. }
            | InputEvent::MultiPress { .. },
        ) => Err(DeckInputError::UnsupportedEvent),
    }
}
