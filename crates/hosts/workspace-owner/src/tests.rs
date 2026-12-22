//! Owner rules of `14-workspace.md` and `14-workspace-rpc.md`, driven
//! through a real sync `Owner` so every batch must commit and match the
//! typed tree.

use std::collections::{BTreeMap, BTreeSet};

use lattice_sync_owner::Owner;
use lattice_sync_state::{Batch, Node, ObjectNode, validate_tree};
use lattice_workspace::{
    InstanceId, METHOD_SESSION_CREATE, METHOD_SESSION_KILL, METHOD_SESSION_RENAME,
    METHOD_TAB_CLOSE, METHOD_TAB_RENAME, PlacementAttachRequest, PlacementDetachRequest,
    SessionCreateRequest, SessionCreateResponse, SessionKillRequest, SessionKillResponse,
    SessionRenameRequest, SessionRenameResponse, TabCloseRequest, TabCloseResponse,
    TabCreateRequest, TabRenameRequest, TabRenameResponse, WORKSPACE_STREAM, WSPC_MAX_ID_BYTES,
    WSPC_MAX_PLACEMENTS, WSPC_MAX_SESSIONS, WSPC_MAX_TABS, WSPC_MAX_TITLE_BYTES, WorkspaceError,
    encode_canonical, validate_workspace_v1, workspace_registry_v1,
};

use crate::model::{Model, Placement, Session, Tab};
use crate::{
    Handled, Observed, WORKSPACE_METHODS, WORKSPACE_SCHEMA_VERSION, WorkspaceCall, WorkspaceOwner,
};

const PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const OTHER_PROJECT: &str = "6b6b6b6b6b6b6b6b6b6b6b6b6b6b6b6b";
const ABSENT_PROJECT: &str = "7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c";
const PANE: &str = "0000000000000000000000000000000a";
const PANE_OTHER: &str = "0000000000000000000000000000000b";
const PROJECT_MODE_OTHER: &str = "0000000000000000000000000000000c";
const WORKER_MODE: &str = "0000000000000000000000000000000d";
const CLOSING_OTHER: &str = "0000000000000000000000000000000e";
const ABSENT_IID: &str = "0000000000000000000000000000000f";
const INCARNATION: u64 = 0x1234;

fn record(mode: &str, phase: &str, project: Option<&str>) -> Node {
    let mut fields = BTreeMap::from([
        ("app".to_owned(), Node::string("dev.lattice.sample")),
        ("package".to_owned(), Node::string("pkg")),
        ("mode".to_owned(), Node::string(mode)),
        ("phase".to_owned(), Node::string(phase)),
        ("params".to_owned(), Node::string("")),
        ("extension_points".to_owned(), Node::List(Vec::new())),
    ]);
    if let Some(project) = project {
        fields.insert("project".to_owned(), Node::string(project));
    }
    Node::Object(ObjectNode {
        type_name: "instance".to_owned(),
        fields,
    })
}

fn directory() -> Node {
    Node::Map(BTreeMap::from([
        (PANE.to_owned(), record("pane", "running", Some(PROJECT))),
        (
            PANE_OTHER.to_owned(),
            record("pane", "running", Some(OTHER_PROJECT)),
        ),
        (
            PROJECT_MODE_OTHER.to_owned(),
            record("project", "running", Some(OTHER_PROJECT)),
        ),
        (WORKER_MODE.to_owned(), record("worker", "failed", None)),
        (
            CLOSING_OTHER.to_owned(),
            record("pane", "closing", Some(OTHER_PROJECT)),
        ),
    ]))
}

/// A workspace core beside a real sync owner serving `/workspace`.
struct Fixture {
    core: WorkspaceOwner,
    owner: Owner,
    directory: Node,
    projects: BTreeSet<String>,
}

impl Fixture {
    fn new() -> Self {
        Self::seeded(Model::default())
    }

    fn seeded(model: Model) -> Self {
        let core = WorkspaceOwner::seeded(INCARNATION, model);
        let mut owner = Owner::new();
        owner
            .register_stream(core.stream_spec(INCARNATION))
            .expect("register /workspace");
        Self {
            core,
            owner,
            directory: directory(),
            projects: BTreeSet::from([PROJECT.to_owned(), OTHER_PROJECT.to_owned()]),
        }
    }

    fn tip(&self) -> u64 {
        self.owner.tip(WORKSPACE_STREAM).expect("registered")
    }

    fn call(&mut self, call: WorkspaceCall) -> Handled {
        let tip = self.tip();
        let projects = self.projects.clone();
        let has_project = move |id: &str| projects.contains(id);
        let observed = Observed::new(Some(&self.directory), &has_project);
        let owner = &mut self.owner;
        let handled = self
            .core
            .handle(&call, &observed, |batch: &Batch, _next: &Node| {
                owner.apply(WORKSPACE_STREAM, batch)
            })
            .expect("commit");
        let state = self.owner.state(WORKSPACE_STREAM).expect("state");
        assert_eq!(state, &self.core.root(), "case=owner-matches-core");
        assert!(validate_workspace_v1(state), "case=valid-tree");
        let advanced = self.tip() - tip;
        let want = u64::from(handled.answer().error().is_none());
        assert_eq!(advanced, want, "case=one-batch-per-applied-action");
        handled
    }

    fn session(&mut self, project: &str, title: &str) -> Result<String, WorkspaceError> {
        outcome(
            self.call(WorkspaceCall::SessionCreate(SessionCreateRequest {
                project: project.to_owned(),
                title: title.to_owned(),
            })),
        )
    }

    fn tab(&mut self, session: &str, title: &str) -> Result<String, WorkspaceError> {
        outcome(self.call(WorkspaceCall::TabCreate(TabCreateRequest {
            session: session.to_owned(),
            title: title.to_owned(),
        })))
    }

    fn attach(&mut self, tab: &str, instance: &str) -> Result<String, WorkspaceError> {
        outcome(
            self.call(WorkspaceCall::PlacementAttach(PlacementAttachRequest {
                tab: tab.to_owned(),
                instance: instance.to_owned(),
            })),
        )
    }

    fn detach(&mut self, placement: &str) -> (Result<String, WorkspaceError>, Option<InstanceId>) {
        let handled = self.call(WorkspaceCall::PlacementDetach(PlacementDetachRequest {
            placement: placement.to_owned(),
        }));
        let closed = handled.last_placement_closed().cloned();
        (outcome(handled), closed)
    }

    /// One session of [`PROJECT`] with one tab; returns the tab id.
    fn one_tab(&mut self) -> String {
        let session = self.session(PROJECT, "s").expect("session");
        self.tab(&session, "t").expect("tab")
    }
}

fn outcome(handled: Handled) -> Result<String, WorkspaceError> {
    match handled.answer().error() {
        Some(error) => Err(error),
        None => Ok(handled.answer().created().unwrap_or_default().to_owned()),
    }
}

// --- session.create (WSPC-36, WSR-15) ---

#[test]
fn session_create_in_a_known_project_binds_the_project() {
    let mut fx = Fixture::new();
    let id = fx.session(PROJECT, "Build").expect("created");
    let Node::Object(root) = fx.core.root() else {
        panic!("root object");
    };
    let Some(Node::List(sessions)) = root.fields.get("sessions") else {
        panic!("sessions list");
    };
    let Some(Node::Object(session)) = sessions.first() else {
        panic!("one session");
    };
    assert_eq!(session.fields.get("id"), Some(&Node::string(&id)));
    assert_eq!(session.fields.get("project"), Some(&Node::string(PROJECT)));
    assert_eq!(session.fields.get("title"), Some(&Node::string("Build")));
}

#[test]
fn session_create_names_no_absent_or_malformed_project() {
    let mut fx = Fixture::new();
    for project in [ABSENT_PROJECT, "", "not-a-project", &PROJECT.to_uppercase()] {
        assert_eq!(
            fx.session(project, "s"),
            Err(WorkspaceError::UnknownProject),
            "case={project}"
        );
    }
}

#[test]
fn unknown_project_precedes_bounds_exceeded() {
    let mut fx = Fixture::new();
    let long = "t".repeat(WSPC_MAX_TITLE_BYTES + 1);
    assert_eq!(
        fx.session(ABSENT_PROJECT, &long),
        Err(WorkspaceError::UnknownProject)
    );
    assert_eq!(
        fx.session(PROJECT, &long),
        Err(WorkspaceError::BoundsExceeded)
    );
}

#[test]
fn sessions_stop_at_wspc_max_sessions() {
    let mut fx = Fixture::new();
    for index in 0..WSPC_MAX_SESSIONS {
        assert!(fx.session(PROJECT, "s").is_ok(), "case={index}");
    }
    assert_eq!(
        fx.session(PROJECT, "s"),
        Err(WorkspaceError::BoundsExceeded)
    );
}

// --- tab.create ---

#[test]
fn tab_create_needs_a_present_session() {
    let mut fx = Fixture::new();
    let session = fx.session(PROJECT, "s").expect("session");
    assert!(fx.tab(&session, "t").is_ok());
    let overbound = "s".repeat(WSPC_MAX_ID_BYTES + 1);
    for id in ["absent", overbound.as_str()] {
        assert_eq!(
            fx.tab(id, "t"),
            Err(WorkspaceError::UnknownSession),
            "case={id}"
        );
    }
    for index in 1..WSPC_MAX_TABS {
        assert!(fx.tab(&session, "t").is_ok(), "case={index}");
    }
    assert_eq!(fx.tab(&session, "t"), Err(WorkspaceError::BoundsExceeded));
}

// --- placement.attach (WSR-9 order) ---

#[test]
fn attach_reports_the_first_missing_reference_in_field_order() {
    let mut fx = Fixture::new();
    let tab = fx.one_tab();
    assert_eq!(fx.attach("absent", "bad"), Err(WorkspaceError::UnknownTab));
    for instance in [ABSENT_IID, "bad", &PANE.to_uppercase()] {
        assert_eq!(
            fx.attach(&tab, instance),
            Err(WorkspaceError::UnknownInstance),
            "case={instance}"
        );
    }
}

#[test]
fn attach_checks_closing_then_project_then_duplicate() {
    let mut fx = Fixture::new();
    let tab = fx.one_tab();
    // A closing pane of another project fails `instance_closing` first.
    assert_eq!(
        fx.attach(&tab, CLOSING_OTHER),
        Err(WorkspaceError::InstanceClosing)
    );
    // WSPC-39: a pane-mode instance of another project.
    assert_eq!(
        fx.attach(&tab, PANE_OTHER),
        Err(WorkspaceError::ProjectMismatch)
    );
    let placement = fx.attach(&tab, PANE).expect("attach");
    assert!(!placement.is_empty());
    assert_eq!(
        fx.attach(&tab, PANE),
        Err(WorkspaceError::DuplicateAttachment)
    );
}

#[test]
fn project_mismatch_applies_only_to_pane_mode() {
    let mut fx = Fixture::new();
    let tab = fx.one_tab();
    // WSR-22: scoped instances of another project attach; WSR-13: a failed
    // phase attaches and renders its own state.
    assert!(fx.attach(&tab, PROJECT_MODE_OTHER).is_ok());
    assert!(fx.attach(&tab, WORKER_MODE).is_ok());
}

#[test]
fn one_instance_attaches_in_several_tabs() {
    let mut fx = Fixture::new();
    let first = fx.one_tab();
    let session = fx.session(PROJECT, "s2").expect("session");
    let second = fx.tab(&session, "t2").expect("tab");
    assert!(fx.attach(&first, PANE).is_ok());
    assert!(fx.attach(&second, PANE).is_ok(), "WSR-17");
}

#[test]
fn placements_stop_at_wspc_max_placements() {
    let mut fx = Fixture::new();
    let tab = fx.one_tab();
    let iids: Vec<String> = (0..=WSPC_MAX_PLACEMENTS)
        .map(|index| format!("{:032x}", 0x100 + index))
        .collect();
    let Node::Map(records) = &mut fx.directory else {
        panic!("directory map");
    };
    for iid in &iids {
        records.insert(iid.clone(), record("worker", "running", None));
    }
    for iid in iids.iter().take(WSPC_MAX_PLACEMENTS) {
        assert!(fx.attach(&tab, iid).is_ok(), "case={iid}");
    }
    let last = iids.last().expect("one over the bound");
    assert_eq!(fx.attach(&tab, last), Err(WorkspaceError::BoundsExceeded));
}

/// One session of [`PROJECT`] with `WSPC_MAX_TABS` full tabs, each placing
/// every iid of `iids` once.
fn full_model(iids: &[String]) -> Model {
    let tabs = (0..WSPC_MAX_TABS)
        .map(|t| Tab {
            id: format!("t{t}"),
            title: String::new(),
            placements: iids
                .iter()
                .enumerate()
                .map(|(p, iid)| Placement {
                    id: format!("p{t}-{p}"),
                    instance: iid.clone(),
                })
                .collect(),
        })
        .collect();
    Model {
        sessions: vec![Session {
            id: "s0".to_owned(),
            project: PROJECT.to_owned(),
            title: String::new(),
            tabs,
        }],
    }
}

#[test]
fn a_tree_over_the_sync_node_bound_is_bounds_exceeded() {
    // 64 tabs of 64 placements is within the WSPC bounds but exceeds the
    // sync tree bounds, so the owner trims by rejection (WSPC-27, SP-29).
    let iids: Vec<String> = (0..WSPC_MAX_PLACEMENTS)
        .map(|index| format!("{:032x}", 0x100 + index))
        .collect();
    let registry = workspace_registry_v1();
    let mut model = full_model(&iids);
    // Drop trailing placements until the tree fits the sync bounds.
    let mut removed = None;
    while validate_tree(&model.to_node(), &registry).is_err() {
        let tabs = &mut model.sessions.first_mut().expect("session").tabs;
        let tab = tabs
            .iter_mut()
            .rev()
            .find(|tab| !tab.placements.is_empty())
            .expect("a placement left");
        let placement = tab.placements.pop().expect("non-empty");
        removed = Some((tab.id.clone(), placement));
    }
    let (tab, placement) = removed.expect("the full tree exceeds the sync bounds");
    let mut over = model.clone();
    let at = over.tab(&tab).expect("tab");
    over.tab_at_mut(at)
        .expect("tab")
        .placements
        .push(placement.clone());
    assert!(validate_workspace_v1(&over.to_node()), "case=within-wspc");
    assert!(
        validate_tree(&over.to_node(), &registry).is_err(),
        "case=over-sync"
    );

    let mut fx = Fixture::seeded(model);
    let Node::Map(records) = &mut fx.directory else {
        panic!("directory map");
    };
    for iid in &iids {
        records.insert(iid.clone(), record("worker", "running", None));
    }
    assert_eq!(
        fx.attach(&tab, &placement.instance),
        Err(WorkspaceError::BoundsExceeded)
    );
}

// --- placement.detach (WSPC-14, IM-12) ---

#[test]
fn detach_reports_the_instance_left_without_placements() {
    let mut fx = Fixture::new();
    let first = fx.one_tab();
    let session = fx.session(PROJECT, "s2").expect("session");
    let second = fx.tab(&session, "t2").expect("tab");
    let a = fx.attach(&first, PANE).expect("attach");
    let b = fx.attach(&second, PANE).expect("attach");
    assert_eq!(
        fx.detach("absent"),
        (Err(WorkspaceError::UnknownPlacement), None)
    );
    assert_eq!(fx.detach(&a), (Ok(String::new()), None), "case=not-last");
    assert_eq!(
        fx.detach(&a),
        (Err(WorkspaceError::UnknownPlacement), None),
        "case=gone"
    );
    let last = InstanceId::new(PANE).expect("iid");
    assert_eq!(fx.detach(&b), (Ok(String::new()), Some(last)), "case=last");
}

// --- atomicity and ids (WSR-14, WSPC-6) ---

#[test]
fn a_failed_commit_leaves_the_workspace_unchanged() {
    let mut fx = Fixture::new();
    let before = fx.core.root();
    let has_project = |id: &str| id == PROJECT;
    let observed = Observed::new(Some(&fx.directory), &has_project);
    let call = WorkspaceCall::SessionCreate(SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: "s".to_owned(),
    });
    let failed = fx.core.handle(&call, &observed, |_, _| Err("store"));
    assert_eq!(failed, Err("store"));
    assert_eq!(fx.core.root(), before);
    // The next allocated id is unaffected by the failure.
    let id = fx.session(PROJECT, "s").expect("session");
    assert_eq!(id, format!("s-{INCARNATION:016x}-0"));
}

#[test]
fn allocated_ids_are_unique_bounded_and_epoch_scoped() {
    let mut fx = Fixture::new();
    let session = fx.session(PROJECT, "s").expect("session");
    let tab = fx.tab(&session, "t").expect("tab");
    let placement = fx.attach(&tab, PANE).expect("placement");
    let ids = BTreeSet::from([session.clone(), tab.clone(), placement.clone()]);
    assert_eq!(ids.len(), 3);
    for id in [&session, &tab, &placement] {
        assert!(id.len() <= WSPC_MAX_ID_BYTES, "case={id}");
        assert!(id.contains(&format!("{INCARNATION:016x}")), "case={id}");
    }
}

#[test]
fn decode_resets_malformed_requests_and_unknown_methods() {
    let request = SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: "s".to_owned(),
    };
    let bytes = encode_canonical(&request);
    assert_eq!(
        WorkspaceCall::decode(METHOD_SESSION_CREATE, &bytes),
        Some(WorkspaceCall::SessionCreate(request))
    );
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(
        WorkspaceCall::decode(METHOD_SESSION_CREATE, &trailing),
        None
    );
    assert_eq!(
        WorkspaceCall::decode("workspace.session.unknown", &bytes),
        None
    );
}

#[test]
fn answers_encode_the_method_response_enums() {
    let mut fx = Fixture::new();
    let created = fx.call(WorkspaceCall::SessionCreate(SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: String::new(),
    }));
    let id = created.answer().created().expect("created").to_owned();
    assert_eq!(
        created.answer().encode(),
        encode_canonical(&SessionCreateResponse::Ok(id))
    );
    let refused = fx.call(WorkspaceCall::PlacementDetach(PlacementDetachRequest {
        placement: "absent".to_owned(),
    }));
    // WSR-3: variant 1 = error, then WSR-7 index 2 = unknown_placement.
    assert_eq!(refused.answer().encode(), [1, 2]);
}

#[test]
fn the_stream_registers_as_workspace_schema_version_one() {
    assert_eq!(WORKSPACE_SCHEMA_VERSION, 1, "WSPC-19");
    let spec = WorkspaceOwner::new(INCARNATION).stream_spec(INCARNATION);
    assert_eq!(spec.name, WORKSPACE_STREAM);
    assert_eq!(spec.schema_version, WORKSPACE_SCHEMA_VERSION);
    assert_eq!(spec.incarnation, INCARNATION);
    assert_eq!(
        WORKSPACE_METHODS,
        [
            "workspace.session.create",
            "workspace.session.rename",
            "workspace.session.kill",
            "workspace.tab.create",
            "workspace.tab.rename",
            "workspace.tab.close",
            "workspace.tab.kill",
            "workspace.placement.attach",
            "workspace.placement.detach",
        ]
    );
    for method in WORKSPACE_METHODS {
        assert_eq!(
            WorkspaceCall::decode(method, &[0xff]),
            None,
            "case={method}"
        );
    }
}

// --- durability (WST-5, WST-10 of 14-workspace-store.md) ---

// WST-5: the stored tree loads into an owner serving the same tree, and
// round-trips losslessly through to_node.
#[test]
fn a_loaded_tree_round_trips_through_the_owner() {
    let mut fx = Fixture::new();
    let session = fx.session(PROJECT, "Build").expect("session");
    let tab = fx.tab(&session, "Main").expect("tab");
    fx.attach(&tab, PANE).expect("placement");
    let tree = fx.core.root();
    let loaded = WorkspaceOwner::from_tree(INCARNATION, &tree).expect("valid tree loads");
    assert_eq!(loaded.root(), tree, "case=round trip");
}

// WST-10: even when the fresh epoch collides with the stored one, newly
// allocated ids never name a loaded record.
#[test]
fn allocation_never_reuses_a_loaded_id_even_at_a_colliding_epoch() {
    let mut fx = Fixture::new();
    let first = fx.session(PROJECT, "one").expect("first session");
    assert_eq!(first, format!("s-{INCARNATION:016x}-0"), "case=first id");
    let tree = fx.core.root();
    // The restart draws the same incarnation: the worst case of WST-10.
    let mut loaded = WorkspaceOwner::from_tree(INCARNATION, &tree).expect("loads");
    let projects = BTreeSet::from([PROJECT.to_owned()]);
    let has_project = move |id: &str| projects.contains(id);
    let directory = directory();
    let observed = Observed::new(Some(&directory), &has_project);
    let call = WorkspaceCall::SessionCreate(SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: "two".to_owned(),
    });
    let handled = loaded
        .handle(&call, &observed, |_: &Batch, _: &Node| Ok::<(), ()>(()))
        .expect("commit");
    let second = match handled.answer() {
        crate::WorkspaceAnswer::SessionCreate(SessionCreateResponse::Ok(id)) => id.clone(),
        other => panic!("case=create answers {other:?}"),
    };
    assert_ne!(second, first, "case=no reuse");
    // Both sessions live in one valid tree.
    assert!(validate_workspace_v1(&loaded.root()), "case=valid");
    let Node::Object(root) = loaded.root() else {
        panic!("case=root object");
    };
    let Some(Node::List(sessions)) = root.fields.get("sessions") else {
        panic!("case=sessions list");
    };
    assert_eq!(sessions.len(), 2, "case=both sessions");
}

// WSPC-43, WSPC-44: removing all placements of one instance across tabs is
// one atomic delta batch that leaves other placements intact.
#[test]
fn remove_placements_prunes_every_reference_in_one_batch() {
    let mut fx = Fixture::new();
    let session = fx.session(PROJECT, "Build").expect("session");
    let first = fx.tab(&session, "A").expect("tab a");
    let second = fx.tab(&session, "B").expect("tab b");
    fx.attach(&first, PANE).expect("place one");
    fx.attach(&second, PANE).expect("place second");
    let tip = fx.tip();
    let instance = InstanceId::new(PANE).expect("iid");
    let Fixture { core, owner, .. } = &mut fx;
    let removed = core
        .remove_placements(&instance, |batch: &Batch, next: &Node| {
            assert!(validate_workspace_v1(next), "case=valid-next");
            owner.apply(WORKSPACE_STREAM, batch)
        })
        .expect("commit");
    assert!(removed, "case=removed");
    assert_eq!(fx.tip() - tip, 1, "case=one-batch");
    assert!(!fx.core.attaches(&instance), "case=target-gone");
    let Node::Object(root) = fx.core.root() else {
        panic!("case=root object");
    };
    assert!(
        matches!(root.fields.get("sessions"), Some(Node::List(list)) if list.len() == 1),
        "case=session-and-tabs-kept"
    );
    let Fixture { core, owner, .. } = &mut fx;
    let again = core
        .remove_placements(&instance, |batch: &Batch, _next: &Node| {
            owner.apply(WORKSPACE_STREAM, batch)
        })
        .expect("commit");
    assert!(!again, "case=idempotent-when-absent");
    assert_eq!(fx.tip() - tip, 1, "case=no-empty-batch");
}

// --- rename, close, kill (WSPC-47 to WSPC-50, WSR-9) ---

#[test]
fn wspc47_session_and_tab_rename_update_only_title_and_check_bounds() {
    let mut fx = Fixture::new();
    let s = fx.session(PROJECT, "Old").expect("session");
    let t = fx.tab(&s, "OldTab").expect("tab");
    fx.attach(&t, PANE).expect("attach");
    assert!(fx.core.has_session_for_project(PROJECT));
    assert!(!fx.core.has_session_for_project(OTHER_PROJECT));

    // Unknown ids fail with unknown_session / unknown_tab.
    let bad_session = fx.call(WorkspaceCall::SessionRename(SessionRenameRequest {
        session: "missing".to_owned(),
        title: "New".to_owned(),
    }));
    assert_eq!(
        bad_session.answer().error(),
        Some(WorkspaceError::UnknownSession)
    );
    let bad_tab = fx.call(WorkspaceCall::TabRename(TabRenameRequest {
        tab: "missing".to_owned(),
        title: "New".to_owned(),
    }));
    assert_eq!(bad_tab.answer().error(), Some(WorkspaceError::UnknownTab));

    // Overlong title fails with bounds_exceeded.
    let over_title = "t".repeat(WSPC_MAX_TITLE_BYTES + 1);
    let over_session = fx.call(WorkspaceCall::SessionRename(SessionRenameRequest {
        session: s.clone(),
        title: over_title.clone(),
    }));
    assert_eq!(
        over_session.answer().error(),
        Some(WorkspaceError::BoundsExceeded)
    );
    let over_tab = fx.call(WorkspaceCall::TabRename(TabRenameRequest {
        tab: t.clone(),
        title: over_title,
    }));
    assert_eq!(
        over_tab.answer().error(),
        Some(WorkspaceError::BoundsExceeded)
    );

    // Valid renames update only title and keep id, project, and placements intact.
    let ok_session = fx.call(WorkspaceCall::SessionRename(SessionRenameRequest {
        session: s.clone(),
        title: "RenamedSession".to_owned(),
    }));
    assert_eq!(
        ok_session.answer(),
        &crate::WorkspaceAnswer::SessionRename(SessionRenameResponse::Ok)
    );
    let ok_tab = fx.call(WorkspaceCall::TabRename(TabRenameRequest {
        tab: t.clone(),
        title: "RenamedTab".to_owned(),
    }));
    assert_eq!(
        ok_tab.answer(),
        &crate::WorkspaceAnswer::TabRename(TabRenameResponse::Ok)
    );
    let model = fx.core.model();
    assert_eq!(model.sessions.len(), 1);
    assert_eq!(model.sessions[0].id, s);
    assert_eq!(model.sessions[0].project, PROJECT);
    assert_eq!(model.sessions[0].title, "RenamedSession");
    assert_eq!(model.sessions[0].tabs[0].id, t);
    assert_eq!(model.sessions[0].tabs[0].title, "RenamedTab");
    assert_eq!(model.sessions[0].tabs[0].placements.len(), 1);
}

#[test]
fn wspc48_tab_close_keeps_empty_session_and_returns_only_unattached_instances() {
    let mut fx = Fixture::new();
    let s1 = fx.session(PROJECT, "S1").expect("s1");
    let s2 = fx.session(PROJECT, "S2").expect("s2");
    let t1 = fx.tab(&s1, "T1").expect("t1");
    let t2 = fx.tab(&s2, "T2").expect("t2");
    fx.attach(&t1, PANE).expect("p1");
    fx.attach(&t1, WORKER_MODE).expect("p2");
    fx.attach(&t2, WORKER_MODE).expect("p3");

    let missing = fx.call(WorkspaceCall::TabClose(TabCloseRequest {
        tab: "missing".to_owned(),
    }));
    assert_eq!(missing.answer().error(), Some(WorkspaceError::UnknownTab));

    let closed = fx.call(WorkspaceCall::TabClose(TabCloseRequest { tab: t1 }));
    assert_eq!(
        closed.answer(),
        &crate::WorkspaceAnswer::TabClose(TabCloseResponse::Ok)
    );
    // PANE is unattached, WORKER_MODE is still attached in t2.
    assert_eq!(
        closed.detached_instances(),
        &[InstanceId::new(PANE).expect("iid")]
    );
    // Parent session s1 remains even though its tabs are empty (WSPC-46, WSPC-48).
    assert_eq!(fx.core.model().sessions.len(), 2);
    assert_eq!(fx.core.model().sessions[0].id, s1);
    assert!(fx.core.model().sessions[0].tabs.is_empty());
}

#[test]
fn wspc49_session_kill_removes_session_and_returns_unique_unattached_instances() {
    let mut fx = Fixture::new();
    let s1 = fx.session(PROJECT, "S1").expect("s1");
    let s2 = fx.session(OTHER_PROJECT, "S2").expect("s2");
    let t1 = fx.tab(&s1, "T1").expect("t1");
    let t2 = fx.tab(&s1, "T2").expect("t2");
    let t3 = fx.tab(&s2, "T3").expect("t3");
    // PANE appears in two tabs of s1 (should be returned once); WORKER_MODE also in s2.
    fx.attach(&t1, PANE).expect("p1");
    fx.attach(&t2, PANE).expect("p2");
    fx.attach(&t1, WORKER_MODE).expect("p3");
    fx.attach(&t3, WORKER_MODE).expect("p4");

    let missing = fx.call(WorkspaceCall::SessionKill(SessionKillRequest {
        session: "missing".to_owned(),
    }));
    assert_eq!(
        missing.answer().error(),
        Some(WorkspaceError::UnknownSession)
    );

    let killed = fx.call(WorkspaceCall::SessionKill(SessionKillRequest {
        session: s1,
    }));
    assert_eq!(
        killed.answer(),
        &crate::WorkspaceAnswer::SessionKill(SessionKillResponse::Ok)
    );
    assert_eq!(
        killed.detached_instances(),
        &[InstanceId::new(PANE).expect("iid")]
    );
    assert!(!fx.core.has_session_for_project(PROJECT));
    assert!(fx.core.has_session_for_project(OTHER_PROJECT));
    assert_eq!(fx.core.model().sessions.len(), 1);
    assert_eq!(fx.core.model().sessions[0].id, s2);
}

#[test]
fn decode_accepts_new_workspace_methods() {
    assert_eq!(
        WorkspaceCall::decode(
            METHOD_SESSION_RENAME,
            &encode_canonical(&SessionRenameRequest {
                session: "s".to_owned(),
                title: "t".to_owned(),
            })
        ),
        Some(WorkspaceCall::SessionRename(SessionRenameRequest {
            session: "s".to_owned(),
            title: "t".to_owned(),
        }))
    );
    assert_eq!(
        WorkspaceCall::decode(
            METHOD_SESSION_KILL,
            &encode_canonical(&SessionKillRequest {
                session: "s".to_owned(),
            })
        ),
        Some(WorkspaceCall::SessionKill(SessionKillRequest {
            session: "s".to_owned(),
        }))
    );
    assert_eq!(
        WorkspaceCall::decode(
            METHOD_TAB_RENAME,
            &encode_canonical(&TabRenameRequest {
                tab: "t".to_owned(),
                title: "n".to_owned(),
            })
        ),
        Some(WorkspaceCall::TabRename(TabRenameRequest {
            tab: "t".to_owned(),
            title: "n".to_owned(),
        }))
    );
    assert_eq!(
        WorkspaceCall::decode(
            METHOD_TAB_CLOSE,
            &encode_canonical(&TabCloseRequest {
                tab: "t".to_owned(),
            })
        ),
        Some(WorkspaceCall::TabClose(TabCloseRequest {
            tab: "t".to_owned(),
        }))
    );
}

// WSPC-51, WSR-26: tab.kill removes the tab as tab.close does.
#[test]
fn wspc51_tab_kill_removes_the_tab_and_returns_unattached_instances() {
    let mut fx = Fixture::new();
    let s1 = fx.session(PROJECT, "S1").expect("s1");
    let t1 = fx.tab(&s1, "T1").expect("t1");
    let t2 = fx.tab(&s1, "T2").expect("t2");
    fx.attach(&t1, PANE).expect("p1");
    fx.attach(&t1, WORKER_MODE).expect("p2");
    fx.attach(&t2, WORKER_MODE).expect("p3");

    let kill = |tab: &str| {
        WorkspaceCall::decode(
            "workspace.tab.kill",
            &encode_canonical(&lattice_workspace::TabKillRequest {
                tab: tab.to_owned(),
            }),
        )
        .expect("decodes")
    };
    let missing = fx.call(kill("missing"));
    assert_eq!(missing.answer().error(), Some(WorkspaceError::UnknownTab));

    let killed = fx.call(kill(&t1));
    assert_eq!(killed.answer().encode(), [0]);
    assert_eq!(
        killed.detached_instances(),
        &[InstanceId::new(PANE).expect("iid")]
    );
    let tabs = &fx.core.model().sessions[0].tabs;
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].id, t2);
}
