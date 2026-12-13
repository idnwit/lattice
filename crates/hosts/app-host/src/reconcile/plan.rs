//! Reconciliation planning: desired scopes against actual instances.

use std::collections::{BTreeMap, BTreeSet};

use lattice_app_package::{InstanceMode, PackageId};
use lattice_workspace::{IDIR_MAX_INSTANCES, InstanceId};

use super::iid::{pane_iid, scoped_iid};
use super::{Actual, CreateRefusal, Desired, HostAction, ProjectId, StopReason};
use crate::directory::InstancePhase;

/// One desired scope singleton (IM-28, IM-33).
struct Scope<'a> {
    app_id: &'a str,
    package: PackageId,
    mode: InstanceMode,
    project: Option<&'a ProjectId>,
}

/// Plans the actions that reconcile `actual` with the desired scopes.
///
/// Scoped singletons sit at their ID-36 `iid`, so one scope never holds two
/// instances (IM-19). The list holds every stop, then every replace, then
/// every start, each group in `iid` order; stops first free directory
/// capacity. Pane-mode instances are never started here (IM-6) and close
/// only when their bound project is gone. A `closing` instance is left to
/// finish, and a `failed` instance on its selected package stays failed
/// (IM-24, WR-55).
pub fn plan(desired: &Desired, projects: &BTreeSet<ProjectId>, actual: &Actual) -> Vec<HostAction> {
    let scopes = desired_scopes(desired, projects);
    let mut stops = Vec::new();
    let mut replaces = Vec::new();
    for (iid, instance) in actual {
        if instance.phase == InstancePhase::Closing {
            continue;
        }
        if instance.mode == InstanceMode::Pane {
            if instance
                .project
                .as_ref()
                .is_none_or(|p| !projects.contains(p))
            {
                stops.push(stop(iid, StopReason::ProjectRemoved));
            }
            continue;
        }
        match scopes.get(iid) {
            None => stops.push(stop(iid, StopReason::ScopeEnded)),
            Some(scope) if scope.package != instance.package => {
                replaces.push(HostAction::Replace {
                    iid: iid.clone(),
                    package: scope.package,
                })
            }
            Some(_) => {}
        }
    }
    let starts = scopes
        .iter()
        .filter(|(iid, _)| !actual.contains_key(*iid))
        .map(|(iid, scope)| start_action(iid.clone(), scope));
    stops.into_iter().chain(replaces).chain(starts).collect()
}

/// Plans the IM-12 close after the last placement of `iid` closed.
///
/// Scoped instances only lose the placement (IM-22), and an instance
/// already `closing` needs nothing more (IR-18).
pub fn plan_last_placement_closed(actual: &Actual, iid: &InstanceId) -> Option<HostAction> {
    let instance = actual.get(iid)?;
    (instance.mode == InstanceMode::Pane && instance.phase != InstancePhase::Closing)
        .then(|| stop(iid, StopReason::LastPlacementClosed))
}

/// Plans one explicit pane-mode create (IM-6, IR-11) with an `iid` from
/// 128 injected random bits, running the IR-20 checks in table order.
///
/// `project` is the wire string; one that violates ID-25 names no project
/// in the set, so it fails check 4 like any other unknown project.
pub fn plan_create(
    desired: &Desired,
    projects: &BTreeSet<ProjectId>,
    actual: &Actual,
    app_id: &str,
    project: &str,
    random: [u8; 16],
) -> Result<HostAction, CreateRefusal> {
    let selected = desired.get(app_id).ok_or(CreateRefusal::UnknownApp)?;
    if selected.mode != InstanceMode::Pane {
        return Err(CreateRefusal::NotPaneMode);
    }
    let project = ProjectId::new(project)
        .filter(|project| projects.contains(project))
        .ok_or(CreateRefusal::UnknownProject)?;
    if actual.len() >= IDIR_MAX_INSTANCES {
        return Err(CreateRefusal::LimitReached);
    }
    let iid = pane_iid(random);
    if actual.contains_key(&iid) {
        return Err(CreateRefusal::IidTaken);
    }
    Ok(start_action(
        iid,
        &Scope {
            app_id,
            package: selected.package,
            mode: InstanceMode::Pane,
            project: Some(&project),
        },
    ))
}

/// Every desired scope keyed by its ID-36 `iid` (IM-17, IM-29, IM-34).
fn desired_scopes<'a>(
    desired: &'a Desired,
    projects: &'a BTreeSet<ProjectId>,
) -> BTreeMap<InstanceId, Scope<'a>> {
    let mut scopes = BTreeMap::new();
    for (app_id, selected) in desired {
        let scope = |project| Scope {
            app_id,
            package: selected.package,
            mode: selected.mode,
            project,
        };
        match selected.mode {
            InstanceMode::Pane => {}
            InstanceMode::Worker => {
                scopes.insert(scoped_iid(selected.mode, app_id, None), scope(None));
            }
            InstanceMode::Project => {
                for project in projects {
                    let iid = scoped_iid(selected.mode, app_id, Some(project));
                    scopes.insert(iid, scope(Some(project)));
                }
            }
        }
    }
    scopes
}

fn start_action(iid: InstanceId, scope: &Scope<'_>) -> HostAction {
    HostAction::Start {
        iid,
        app_id: scope.app_id.to_owned(),
        package: scope.package,
        mode: scope.mode,
        project: scope.project.cloned(),
    }
}

fn stop(iid: &InstanceId, reason: StopReason) -> HostAction {
    HostAction::Stop {
        iid: iid.clone(),
        reason,
    }
}
