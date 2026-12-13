//! Table tests of IM-12 through IM-27 and the lifecycle table, plus the
//! reconcile-then-apply convergence property.

use std::collections::{BTreeMap, BTreeSet};

use lattice_app_package::{InstanceMode, Manifest, PackageId, Runner};
use lattice_workspace::{IDIR_MAX_INSTANCES, InstanceId};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::{
    Actual, ActualInstance, CreateRefusal, Desired, DesiredApp, HostAction, ProjectId, StopReason,
    desired, pane_iid, plan, plan_create, plan_last_placement_closed, scoped_iid,
};
use crate::directory::InstancePhase;

const WORKER_APP: &str = "dev.test.worker";
const PROJECT_APP: &str = "dev.test.project";
const PANE_APP: &str = "dev.test.pane";
const P1: &str = "11111111111111111111111111111111";
const P2: &str = "22222222222222222222222222222222";

fn pkg(tag: u8) -> PackageId {
    PackageId::of_bytes(&[tag])
}

fn prj(text: &str) -> ProjectId {
    ProjectId::new(text).expect("valid project id")
}

fn projects(ids: &[&str]) -> BTreeSet<ProjectId> {
    ids.iter().map(|id| prj(id)).collect()
}

fn want(entries: &[(&str, InstanceMode, u8)]) -> Desired {
    entries
        .iter()
        .map(|(app, mode, tag)| {
            let app_state = DesiredApp {
                package: pkg(*tag),
                mode: *mode,
            };
            ((*app).to_owned(), app_state)
        })
        .collect()
}

fn worker_iid(app: &str) -> InstanceId {
    scoped_iid(InstanceMode::Worker, app, None)
}

fn project_iid(app: &str, project: &str) -> InstanceId {
    scoped_iid(InstanceMode::Project, app, Some(&prj(project)))
}

fn instance(
    app: &str,
    mode: InstanceMode,
    tag: u8,
    project: Option<&str>,
    phase: InstancePhase,
) -> ActualInstance {
    ActualInstance {
        app_id: app.to_owned(),
        package: pkg(tag),
        mode,
        project: project.map(prj),
        phase,
    }
}

fn start(
    iid: InstanceId,
    app: &str,
    mode: InstanceMode,
    tag: u8,
    project: Option<&str>,
) -> HostAction {
    HostAction::Start {
        iid,
        app_id: app.to_owned(),
        package: pkg(tag),
        mode,
        project: project.map(prj),
    }
}

const fn stop(iid: InstanceId, reason: StopReason) -> HostAction {
    HostAction::Stop { iid, reason }
}

fn pane_id(byte: u8) -> InstanceId {
    pane_iid([byte; 16])
}

struct Case {
    name: &'static str,
    desired: Desired,
    projects: BTreeSet<ProjectId>,
    actual: Actual,
    want: Vec<HostAction>,
}

#[expect(
    clippy::too_many_lines,
    reason = "one table row per IM rule keeps every case visible in one place"
)]
fn cases() -> Vec<Case> {
    use InstanceMode::{Pane, Project, Worker};
    use InstancePhase::{Closing, Failed, Running};
    let worker = || worker_iid(WORKER_APP);
    vec![
        Case {
            name: "IM-15 IM-34 worker singleton starts without an open intent",
            desired: want(&[(WORKER_APP, Worker, 1)]),
            projects: projects(&[]),
            actual: Actual::new(),
            want: vec![start(worker(), WORKER_APP, Worker, 1, None)],
        },
        Case {
            name: "IM-29 one project singleton per existing project",
            desired: want(&[(PROJECT_APP, Project, 1)]),
            projects: projects(&[P1, P2]),
            actual: Actual::new(),
            want: {
                let mut starts = vec![
                    start(
                        project_iid(PROJECT_APP, P1),
                        PROJECT_APP,
                        Project,
                        1,
                        Some(P1),
                    ),
                    start(
                        project_iid(PROJECT_APP, P2),
                        PROJECT_APP,
                        Project,
                        1,
                        Some(P2),
                    ),
                ];
                starts.sort_by(|a, b| action_iid(a).cmp(action_iid(b)));
                starts
            },
        },
        Case {
            name: "IM-6 pane mode is never auto-started",
            desired: want(&[(PANE_APP, Pane, 1)]),
            projects: projects(&[P1]),
            actual: Actual::new(),
            want: vec![],
        },
        Case {
            name: "IM-18 IM-19 IM-20 a running singleton needs nothing",
            desired: want(&[(WORKER_APP, Worker, 1)]),
            projects: projects(&[]),
            actual: Actual::from([(worker(), instance(WORKER_APP, Worker, 1, None, Running))]),
            want: vec![],
        },
        Case {
            name: "IM-13 an unplaced pane instance stays open",
            desired: want(&[(PANE_APP, Pane, 1)]),
            projects: projects(&[P1]),
            actual: Actual::from([(pane_id(7), instance(PANE_APP, Pane, 1, Some(P1), Running))]),
            want: vec![],
        },
        Case {
            name: "IM-23 IM-24 WR-55 a failed singleton is neither restarted nor removed",
            desired: want(&[(WORKER_APP, Worker, 1)]),
            projects: projects(&[]),
            actual: Actual::from([(worker(), instance(WORKER_APP, Worker, 1, None, Failed))]),
            want: vec![],
        },
        Case {
            name: "IM-25 an unavailable package stops the running singleton",
            desired: want(&[]),
            projects: projects(&[]),
            actual: Actual::from([(worker(), instance(WORKER_APP, Worker, 1, None, Running))]),
            want: vec![stop(worker(), StopReason::ScopeEnded)],
        },
        Case {
            name: "IM-27 a rebooted worker starts fresh singletons at the same iid",
            desired: want(&[(WORKER_APP, Worker, 2)]),
            projects: projects(&[]),
            actual: Actual::new(),
            want: vec![start(worker(), WORKER_APP, Worker, 2, None)],
        },
        Case {
            name: "PP-20 ID-35 package update restarts the singleton at the same iid",
            desired: want(&[(WORKER_APP, Worker, 2)]),
            projects: projects(&[]),
            actual: Actual::from([(worker(), instance(WORKER_APP, Worker, 1, None, Running))]),
            want: vec![HostAction::Replace {
                iid: worker(),
                package: pkg(2),
            }],
        },
        Case {
            name: "PP-20 package update restarts a failed singleton on the new package",
            desired: want(&[(WORKER_APP, Worker, 2)]),
            projects: projects(&[]),
            actual: Actual::from([(worker(), instance(WORKER_APP, Worker, 1, None, Failed))]),
            want: vec![HostAction::Replace {
                iid: worker(),
                package: pkg(2),
            }],
        },
        Case {
            name: "PP-21 a pane instance keeps its original package",
            desired: want(&[(PANE_APP, Pane, 2)]),
            projects: projects(&[P1]),
            actual: Actual::from([(pane_id(7), instance(PANE_APP, Pane, 1, Some(P1), Running))]),
            want: vec![],
        },
        Case {
            name: "lifecycle project removal ends the project scope",
            desired: want(&[(PROJECT_APP, Project, 1)]),
            projects: projects(&[]),
            actual: Actual::from([(
                project_iid(PROJECT_APP, P1),
                instance(PROJECT_APP, Project, 1, Some(P1), Running),
            )]),
            want: vec![stop(project_iid(PROJECT_APP, P1), StopReason::ScopeEnded)],
        },
        Case {
            name: "lifecycle project removal closes a bound pane instance",
            desired: want(&[(PANE_APP, Pane, 1)]),
            projects: projects(&[]),
            actual: Actual::from([(pane_id(7), instance(PANE_APP, Pane, 1, Some(P1), Running))]),
            want: vec![stop(pane_id(7), StopReason::ProjectRemoved)],
        },
        Case {
            name: "a closing singleton blocks a second start of its scope",
            desired: want(&[(WORKER_APP, Worker, 1)]),
            projects: projects(&[]),
            actual: Actual::from([(worker(), instance(WORKER_APP, Worker, 1, None, Closing))]),
            want: vec![],
        },
        Case {
            name: "IM-19 a scoped instance off its derived iid is replaced by the singleton",
            desired: want(&[(WORKER_APP, Worker, 1)]),
            projects: projects(&[]),
            actual: Actual::from([(pane_id(9), instance(WORKER_APP, Worker, 1, None, Running))]),
            want: vec![
                stop(pane_id(9), StopReason::ScopeEnded),
                start(worker(), WORKER_APP, Worker, 1, None),
            ],
        },
        Case {
            name: "stops precede replaces precede starts",
            desired: want(&[(WORKER_APP, Worker, 2), (PROJECT_APP, Project, 1)]),
            projects: projects(&[P1]),
            actual: Actual::from([
                (worker(), instance(WORKER_APP, Worker, 1, None, Running)),
                (pane_id(7), instance(PANE_APP, Pane, 1, Some(P2), Running)),
            ]),
            want: vec![
                stop(pane_id(7), StopReason::ProjectRemoved),
                HostAction::Replace {
                    iid: worker(),
                    package: pkg(2),
                },
                start(
                    project_iid(PROJECT_APP, P1),
                    PROJECT_APP,
                    Project,
                    1,
                    Some(P1),
                ),
            ],
        },
    ]
}

fn action_iid(action: &HostAction) -> &InstanceId {
    match action {
        HostAction::Stop { iid, .. }
        | HostAction::Replace { iid, .. }
        | HostAction::Start { iid, .. } => iid,
    }
}

#[test]
fn reconcile_table_matches_instance_mode_rules() {
    for case in cases() {
        let got = plan(&case.desired, &case.projects, &case.actual);
        assert_eq!(got, case.want, "case={}", case.name);
    }
}

#[test]
fn id36_scoped_iid_hashes_the_specified_preimage() {
    // Independent oracle: the preimage is assembled byte by byte here.
    let mut preimage = b"lattice.iid.v1".to_vec();
    preimage.push(1);
    preimage.extend_from_slice(
        &u32::try_from(PROJECT_APP.len())
            .expect("short")
            .to_le_bytes(),
    );
    preimage.extend_from_slice(PROJECT_APP.as_bytes());
    // ID-36: the scope key is the 16 raw bytes the project id names.
    preimage.extend_from_slice(&16_u32.to_le_bytes());
    preimage.extend_from_slice(&[0x11; 16]);
    let hash = blake3::hash(&preimage);
    let want: String = hash.as_bytes()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(project_iid(PROJECT_APP, P1).as_str(), want);
}

#[test]
fn id36_worker_scope_key_is_empty_and_mode_is_hashed() {
    let mut preimage = b"lattice.iid.v1".to_vec();
    preimage.push(2);
    preimage.extend_from_slice(
        &u32::try_from(WORKER_APP.len())
            .expect("short")
            .to_le_bytes(),
    );
    preimage.extend_from_slice(WORKER_APP.as_bytes());
    preimage.extend_from_slice(&0_u32.to_le_bytes());
    let hash = blake3::hash(&preimage);
    let want: String = hash.as_bytes()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(worker_iid(WORKER_APP).as_str(), want);
    assert_ne!(
        scoped_iid(InstanceMode::Worker, WORKER_APP, None),
        scoped_iid(InstanceMode::Project, WORKER_APP, Some(&prj(P1))),
    );
}

#[test]
fn im12_last_placement_close_closes_only_pane_instances() {
    let actual = Actual::from([
        (
            pane_id(1),
            instance(
                PANE_APP,
                InstanceMode::Pane,
                1,
                Some(P1),
                InstancePhase::Running,
            ),
        ),
        (
            pane_id(2),
            instance(
                PANE_APP,
                InstanceMode::Pane,
                1,
                Some(P1),
                InstancePhase::Closing,
            ),
        ),
        (
            worker_iid(WORKER_APP),
            instance(
                WORKER_APP,
                InstanceMode::Worker,
                1,
                None,
                InstancePhase::Running,
            ),
        ),
    ]);
    let rows = [
        (
            "IM-12 pane",
            pane_id(1),
            Some(stop(pane_id(1), StopReason::LastPlacementClosed)),
        ),
        ("IR-18 already closing", pane_id(2), None),
        ("IM-22 scoped placement only", worker_iid(WORKER_APP), None),
        ("unknown iid", pane_id(3), None),
    ];
    for (name, iid, want) in rows {
        assert_eq!(
            plan_last_placement_closed(&actual, &iid),
            want,
            "case={name}"
        );
    }
}

fn running_pane(project: &str) -> ActualInstance {
    instance(
        PANE_APP,
        InstanceMode::Pane,
        1,
        Some(project),
        InstancePhase::Running,
    )
}

/// A directory holding `IDIR_MAX_INSTANCES` pane instances.
fn full_directory() -> Actual {
    (0..IDIR_MAX_INSTANCES)
        .map(|n| {
            let mut bytes = [0_u8; 16];
            bytes[..8].copy_from_slice(&u64::try_from(n).expect("small").to_le_bytes());
            (pane_iid(bytes), running_pane(P1))
        })
        .collect()
}

struct CreateRow<'a> {
    name: &'static str,
    app: &'static str,
    project: &'static str,
    actual: &'a Actual,
    want: Result<HostAction, CreateRefusal>,
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one row per IR-20 check keeps the order visible"
)]
fn ir20_create_checks_run_in_table_order() {
    let desired = want(&[
        (PANE_APP, InstanceMode::Pane, 1),
        (WORKER_APP, InstanceMode::Worker, 1),
    ]);
    let projects = projects(&[P1]);
    let taken = Actual::from([(pane_id(5), running_pane(P1))]);
    let (full, empty) = (full_directory(), Actual::new());
    let unknown = "33333333333333333333333333333333";
    let row = |name, app, project, actual, want| CreateRow {
        name,
        app,
        project,
        actual,
        want,
    };
    let rows = [
        row(
            "unknown app before mode",
            "dev.test.nope",
            unknown,
            &full,
            Err(CreateRefusal::UnknownApp),
        ),
        row(
            "scoped app before project",
            WORKER_APP,
            unknown,
            &full,
            Err(CreateRefusal::NotPaneMode),
        ),
        row(
            "unknown app before an invalid project encoding",
            "dev.test.nope",
            "not-a-project-id",
            &full,
            Err(CreateRefusal::UnknownApp),
        ),
        row(
            "scoped app before an invalid project encoding",
            WORKER_APP,
            "not-a-project-id",
            &full,
            Err(CreateRefusal::NotPaneMode),
        ),
        row(
            "invalid project encoding is an unknown project",
            PANE_APP,
            "not-a-project-id",
            &full,
            Err(CreateRefusal::UnknownProject),
        ),
        row(
            "unknown project before limit",
            PANE_APP,
            unknown,
            &full,
            Err(CreateRefusal::UnknownProject),
        ),
        row(
            "limit",
            PANE_APP,
            P1,
            &full,
            Err(CreateRefusal::LimitReached),
        ),
        row(
            "random id collision",
            PANE_APP,
            P1,
            &taken,
            Err(CreateRefusal::IidTaken),
        ),
        row(
            "IM-6 IM-8 explicit create",
            PANE_APP,
            P1,
            &empty,
            Ok(start(pane_id(5), PANE_APP, InstanceMode::Pane, 1, Some(P1))),
        ),
    ];
    for case in rows {
        let got = plan_create(
            &desired,
            &projects,
            case.actual,
            case.app,
            case.project,
            [5; 16],
        );
        assert_eq!(got, case.want, "case={}", case.name);
    }
}

#[test]
fn desired_selects_one_package_per_app_and_keeps_its_mode() {
    let manifest = |version: &str| {
        Manifest::try_new(
            WORKER_APP.to_owned(),
            version,
            "lattice:app@1.0.0",
            InstanceMode::Worker,
            Runner::Wasm,
            Vec::new(),
        )
        .expect("valid manifest")
    };
    let (old, new) = (manifest("1.0.0"), manifest("1.1.0"));
    let got = desired([(pkg(1), &new), (pkg(2), &old)]);
    let want = BTreeMap::from([(
        WORKER_APP.to_owned(),
        DesiredApp {
            package: pkg(1),
            mode: InstanceMode::Worker,
        },
    )]);
    assert_eq!(got, want);
}

/// The host effect of one action, as a model of `AppHost`.
fn model_apply(actual: &mut Actual, actions: &[HostAction]) {
    for action in actions {
        match action {
            HostAction::Stop { iid, .. } => {
                actual.remove(iid);
            }
            HostAction::Replace { iid, package } => {
                if let Some(instance) = actual.get_mut(iid) {
                    instance.package = *package;
                    instance.phase = InstancePhase::Running;
                }
            }
            HostAction::Start {
                iid,
                app_id,
                package,
                mode,
                project,
            } => {
                let started = ActualInstance {
                    app_id: app_id.clone(),
                    package: *package,
                    mode: *mode,
                    project: project.clone(),
                    phase: InstancePhase::Running,
                };
                assert!(
                    actual.insert(iid.clone(), started).is_none(),
                    "start over a live iid"
                );
            }
        }
    }
}

const APPS: [&str; 3] = ["dev.p.a", "dev.p.b", "dev.p.c"];
const PROJECTS: [&str; 3] = [P1, P2, "33333333333333333333333333333333"];
const MODES: [InstanceMode; 3] = [
    InstanceMode::Pane,
    InstanceMode::Project,
    InstanceMode::Worker,
];
const PHASES: [InstancePhase; 5] = [
    InstancePhase::Starting,
    InstancePhase::Running,
    InstancePhase::Degraded,
    InstancePhase::Failed,
    InstancePhase::Closing,
];

fn arb_desired() -> impl Strategy<Value = Desired> {
    proptest::collection::vec((0_usize..3, 0_usize..3, 0_u8..3), 0..4).prop_map(|rows| {
        rows.into_iter()
            .map(|(app, mode, tag)| {
                let app_state = DesiredApp {
                    package: pkg(tag),
                    mode: MODES[mode],
                };
                (APPS[app].to_owned(), app_state)
            })
            .collect()
    })
}

fn arb_projects() -> impl Strategy<Value = BTreeSet<ProjectId>> {
    proptest::sample::subsequence(PROJECTS.to_vec(), 0..=3)
        .prop_map(|ids| ids.into_iter().map(prj).collect())
}

fn arb_actual() -> impl Strategy<Value = Actual> {
    let row = (
        0_usize..3,
        0_usize..3,
        0_u8..3,
        0_usize..3,
        0_usize..5,
        any::<bool>(),
        any::<[u8; 16]>(),
    );
    proptest::collection::vec(row, 0..8).prop_map(|rows| {
        rows.into_iter()
            .map(|(app, mode, tag, project, phase, derived, random)| {
                let mode = MODES[mode];
                let project = (mode != InstanceMode::Worker).then(|| PROJECTS[project]);
                let iid = match (derived, mode) {
                    (true, InstanceMode::Worker) => worker_iid(APPS[app]),
                    (true, InstanceMode::Project) => project_iid(APPS[app], project.unwrap_or("")),
                    _ => pane_iid(random),
                };
                (iid, instance(APPS[app], mode, tag, project, PHASES[phase]))
            })
            .collect()
    })
}

/// Non-closing scoped instances per `(mode, app, project)` scope.
fn scope_counts(actual: &Actual) -> BTreeMap<(InstanceMode, String, Option<ProjectId>), usize> {
    let mut counts = BTreeMap::new();
    for instance in actual.values() {
        if instance.mode != InstanceMode::Pane && instance.phase != InstancePhase::Closing {
            let key = (
                instance.mode,
                instance.app_id.clone(),
                instance.project.clone(),
            );
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_0061),
        ..ProptestConfig::default()
    })]

    #[test]
    fn reconcile_then_apply_converges_in_one_step(
        desired in arb_desired(),
        projects in arb_projects(),
        mut actual in arb_actual(),
    ) {
        let actions = plan(&desired, &projects, &actual);
        model_apply(&mut actual, &actions);
        prop_assert_eq!(plan(&desired, &projects, &actual), Vec::new());
        for (scope, count) in scope_counts(&actual) {
            prop_assert!(count <= 1, "scope {:?} has {} instances", scope, count);
        }
        // Recompute-from-scratch oracle: every desired scope is held at its
        // derived iid on the selected package unless that iid is closing.
        for (app, wanted) in &desired {
            let scopes: Vec<InstanceId> = match wanted.mode {
                InstanceMode::Pane => Vec::new(),
                InstanceMode::Worker => vec![worker_iid(app)],
                InstanceMode::Project => projects.iter().map(|p| project_iid(app, p.as_str())).collect(),
            };
            for iid in scopes {
                let held = actual.get(&iid);
                prop_assert!(held.is_some(), "scope {} of {} not held", iid, app);
                if let Some(held) = held.filter(|held| held.phase != InstancePhase::Closing) {
                    prop_assert_eq!(held.package, wanted.package);
                }
            }
        }
    }
}
