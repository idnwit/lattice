//! The worker project store and `/projects` (PJ-37 to PJ-43) and the
//! `project.create` checks of PJR-9 through the runtime.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{World, built_in, runtime, runtime_with_entropy};
use lattice_app_host::{InstancePhase, ProjectId, scoped_iid};
use lattice_app_package::{InstanceMode, Package};
use lattice_app_package_build::build_package;
use lattice_app_runtime::{
    FolderCheck, FolderProbe, PRJ_STORE_FILE, PRJ_STORE_MAX_BYTES, ProjectRoots, ProjectStore,
    WorkerRuntime, canonical_dir,
};
use lattice_app_service::Entropy;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sample_package::APP_ID;
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_sync_state::Node;
use lattice_wasm_runtime::{IntentResult, decode_intent_result};
use lattice_workspace::{
    InstanceCreateResponse, METHOD_PROJECT_CREATE, METHOD_PROJECT_REMOVE, METHOD_PROJECT_RENAME,
    METHOD_SESSION_CREATE, METHOD_SESSION_KILL, PRJ_MAX_NAME_BYTES, PROJECTS_STREAM,
    ProjectCreateRequest, ProjectCreateResponse, ProjectError, ProjectRemoveRequest,
    ProjectRemoveResponse, ProjectRenameRequest, ProjectRenameResponse, SessionCreateRequest,
    SessionCreateResponse, SessionKillRequest, SessionKillResponse, decode_canonical,
    encode_canonical, is_valid_id_encoding, projects_registry_v1,
};
use tokio::sync::oneshot;

/// The project the seeded store holds.
const STORED: &str = "0123456789abcdef0123456789abcdef";

/// Writes a store holding [`STORED`] at `folder` with `created` 1.
fn seed(dir: &Path, folder: &Path) {
    let text = format!(
        "[[projects]]\nid = \"{STORED}\"\nname = \"work\"\nfolder = \"{}\"\ncreated = 1\n",
        folder.display()
    );
    std::fs::write(dir.join(PRJ_STORE_FILE), text).expect("seed store");
}

/// The canonical form of a test directory; roots and folders compare in
/// canonical form (FSR-2).
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().expect("canonical test dir")
}

/// Roots allowing everything beneath `root`, with no denied objects.
fn roots_of(root: &Path) -> ProjectRoots {
    ProjectRoots::new(vec![canonical(root)], Vec::new())
}

/// The filesystem probe, run inline: tests have no blocking pool.
fn inline_probe() -> FolderProbe {
    Arc::new(|folder: PathBuf| Box::pin(async move { canonical_dir(&folder) }) as FolderCheck)
}

fn store_runtime(dir: &Path, entropy: Option<Entropy>) -> WorkerRuntime<MemoryStore> {
    probed_runtime(dir, entropy, inline_probe(), roots_of(dir))
}

fn probed_runtime(
    dir: &Path,
    entropy: Option<Entropy>,
    probe: FolderProbe,
    roots: ProjectRoots,
) -> WorkerRuntime<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let store = ProjectStore::load(dir).expect("store loads");
    let runtime = match entropy {
        Some(entropy) => runtime_with_entropy(cache, entropy),
        None => runtime(cache),
    };
    runtime
        .with_projects(store, probe, roots)
        .expect("projects registered")
}

/// A live deck replica of `/projects`: its incarnation and state.
fn replicate(world: &mut World<MemoryStore>) -> (u64, Node) {
    let mut replica = Replica::new(ReplicaConfig {
        stream: PROJECTS_STREAM.to_owned(),
        schema_version: 1,
        registry: projects_registry_v1(),
    })
    .expect("replica");
    let (link_tx, mut link_rx) = oneshot::channel::<ReplicaLink>();
    let rpc = world.deck_rpc();
    world.deck_tasks.push(Box::pin(async move {
        let (driver, link) = open_replica_channel(&rpc).await.expect("open");
        drop(link_tx.send(link));
        drop(driver.serve().await);
    }));
    let mut link = None;
    for _ in 0..common::MAX_STEPS {
        world.step();
        if link.is_none() {
            link = link_rx.try_recv().ok();
        }
        if let Some(link) = link.as_mut() {
            link.pump(&mut replica);
        }
        if replica.phase() == Phase::Live {
            let state = replica.state().cloned().expect("live state");
            return (replica.incarnation(), state);
        }
    }
    panic!("case=projects replica never went live");
}

fn create(
    world: &mut World<MemoryStore>,
    name: &str,
    folder: &str,
) -> Option<ProjectCreateResponse> {
    let request = ProjectCreateRequest {
        name: name.to_owned(),
        folder: folder.to_owned(),
    };
    let bytes = world.call(METHOD_PROJECT_CREATE, encode_canonical(&request))?;
    Some(decode_canonical(&bytes).expect("canonical answer"))
}

// PJ-43: an absent store file is an empty project map.
#[test]
fn an_absent_store_serves_an_empty_project_map() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let (_, state) = replicate(&mut world);
    assert_eq!(state, Node::Map(Default::default()), "case=empty");
}

// PJ-41, PJ-13: stored records load at start and bind sessions and
// pane instances (WSPC-36, IR-21).
#[test]
fn a_stored_project_is_served_and_binds_sessions_and_instances() {
    let dir = tempfile::tempdir().expect("data dir");
    seed(dir.path(), dir.path());
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    world.until_provisioned(2);
    let (_, state) = replicate(&mut world);
    let Node::Map(records) = state else {
        panic!("case=root map");
    };
    assert!(records.contains_key(STORED), "case=record served");
    let request = SessionCreateRequest {
        project: STORED.to_owned(),
        title: "Build".to_owned(),
    };
    let bytes = world
        .call(METHOD_SESSION_CREATE, encode_canonical(&request))
        .expect("session answers");
    let session: SessionCreateResponse = decode_canonical(&bytes).expect("canonical");
    assert!(
        matches!(session, SessionCreateResponse::Ok(_)),
        "case=session {session:?}"
    );
    let created = world.create_in(APP_ID, STORED);
    assert!(
        matches!(created, InstanceCreateResponse::Ok(_)),
        "case=instance {created:?}"
    );
}

// PJ-42: an unparsable or invalid store never starts silently empty.
#[test]
fn a_corrupt_store_fails_to_load() {
    let cases = [
        ("not_toml", "[[projects]\n".to_owned()),
        (
            "unknown_key",
            format!(
                "[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"/w\"\ncreated = 1\nextra = 1\n"
            ),
        ),
        (
            "missing_created",
            format!("[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"/w\"\n"),
        ),
        (
            "zero_created",
            format!(
                "[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"/w\"\ncreated = 0\n"
            ),
        ),
        (
            "relative_folder",
            format!("[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"w\"\ncreated = 1\n"),
        ),
        (
            "bad_id",
            "[[projects]]\nid = \"XYZ\"\nname = \"w\"\nfolder = \"/w\"\ncreated = 1\n".to_owned(),
        ),
        (
            "duplicate_id",
            format!(
                "[[projects]]\nid = \"{STORED}\"\nname = \"a\"\nfolder = \"/a\"\ncreated = 1\n[[projects]]\nid = \"{STORED}\"\nname = \"b\"\nfolder = \"/b\"\ncreated = 2\n"
            ),
        ),
        (
            "duplicate_name",
            format!(
                "[[projects]]\nid = \"{STORED}\"\nname = \"a\"\nfolder = \"/a\"\ncreated = 1\n[[projects]]\nid = \"{}\"\nname = \"a\"\nfolder = \"/b\"\ncreated = 2\n",
                "1".repeat(32)
            ),
        ),
        (
            "duplicate_created",
            format!(
                "[[projects]]\nid = \"{STORED}\"\nname = \"a\"\nfolder = \"/a\"\ncreated = 1\n[[projects]]\nid = \"{}\"\nname = \"b\"\nfolder = \"/b\"\ncreated = 1\n",
                "1".repeat(32)
            ),
        ),
    ];
    for (name, text) in cases {
        let dir = tempfile::tempdir().expect("data dir");
        std::fs::write(dir.path().join(PRJ_STORE_FILE), text).expect("write");
        assert!(ProjectStore::load(dir.path()).is_err(), "case={name}");
    }
}

// PJ-44: a store past PRJ_STORE_MAX_BYTES stops start, even when its
// records would parse.
#[test]
fn an_oversized_store_fails_to_load() {
    let dir = tempfile::tempdir().expect("data dir");
    let record =
        format!("[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"/w\"\ncreated = 1\n");
    let padding = "#".repeat(PRJ_STORE_MAX_BYTES);
    std::fs::write(
        dir.path().join(PRJ_STORE_FILE),
        format!("{record}{padding}\n"),
    )
    .expect("write");
    let error = ProjectStore::load(dir.path()).expect_err("oversized");
    assert_eq!(error.code(), "project_store.too_large", "case=too large");
}

// SP-123, PJ-41: a restarted worker serves the same records under a fresh
// incarnation, so a deck replica takes a snapshot.
#[test]
fn a_restart_serves_the_store_under_a_fresh_incarnation() {
    let dir = tempfile::tempdir().expect("data dir");
    seed(dir.path(), dir.path());
    let fill = |byte: u8| -> Entropy {
        Box::new(move |out: &mut [u8]| {
            out.fill(byte);
            true
        })
    };
    let mut first = World::connect(store_runtime(dir.path(), Some(fill(0x11))), &built_in());
    let (first_incarnation, first_state) = replicate(&mut first);
    drop(first.shutdown());
    let mut second = World::connect(store_runtime(dir.path(), Some(fill(0x22))), &built_in());
    let (second_incarnation, second_state) = replicate(&mut second);
    assert_ne!(
        first_incarnation, second_incarnation,
        "case=fresh incarnation"
    );
    assert_eq!(first_state, second_state, "case=records survive");
}

// PJR-9: rows in ascending order, first failure wins; row 6 refuses a
// folder outside every worker root (FS-10, PJ-31).
#[test]
fn project_create_checks_its_rows_in_order() {
    let dir = tempfile::tempdir().expect("data dir");
    let elsewhere = tempfile::tempdir().expect("root dir");
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").expect("file");
    let folder = canonical(dir.path()).display().to_string();
    let mut world = World::connect(
        probed_runtime(dir.path(), None, inline_probe(), roots_of(elsewhere.path())),
        &built_in(),
    );
    let long_name = "n".repeat(PRJ_MAX_NAME_BYTES + 1);
    let long_folder = format!("/{}", "f".repeat(lattice_workspace::PRJ_MAX_FOLDER_BYTES));
    let missing = dir.path().join("missing").display().to_string();
    let file = file.display().to_string();
    let cases = [
        (
            "row2_name",
            long_name.as_str(),
            "relative",
            ProjectError::BoundsExceeded,
        ),
        (
            "row3_folder",
            "w",
            long_folder.as_str(),
            ProjectError::BoundsExceeded,
        ),
        (
            "row4_relative",
            "w",
            "relative",
            ProjectError::InvalidFolder,
        ),
        (
            "row4_missing",
            "w",
            missing.as_str(),
            ProjectError::InvalidFolder,
        ),
        ("row4_file", "w", file.as_str(), ProjectError::InvalidFolder),
        (
            "row6_roots",
            "w",
            folder.as_str(),
            ProjectError::FolderDenied,
        ),
    ];
    for (name, project, folder, want) in cases {
        let got = create(&mut world, project, folder);
        assert_eq!(got, Some(ProjectCreateResponse::Error(want)), "case={name}");
    }
    let reset = world.call(METHOD_PROJECT_CREATE, vec![0xff]);
    assert_eq!(reset, None, "case=row1_reset");
}

// PJR-12, PJR-14: a folder check that never finishes holds only its own
// call; the deck's other calls still complete.
#[test]
fn a_stuck_folder_check_delays_only_its_own_call() {
    let dir = tempfile::tempdir().expect("data dir");
    seed(dir.path(), dir.path());
    let stuck: FolderProbe =
        Arc::new(|_folder: PathBuf| Box::pin(std::future::pending()) as FolderCheck);
    let mut world = World::connect(
        probed_runtime(dir.path(), None, stuck, roots_of(dir.path())),
        &built_in(),
    );
    let (tx, mut answer) = oneshot::channel();
    let rpc = world.deck_rpc();
    let request = encode_canonical(&ProjectCreateRequest {
        name: "w".to_owned(),
        folder: dir.path().display().to_string(),
    });
    world.deck_tasks.push(Box::pin(async move {
        drop(
            tx.send(
                rpc.unary_call_bytes(METHOD_PROJECT_CREATE, &request)
                    .await
                    .ok(),
            ),
        );
    }));
    let session = SessionCreateRequest {
        project: STORED.to_owned(),
        title: "Build".to_owned(),
    };
    let bytes = world
        .call(METHOD_SESSION_CREATE, encode_canonical(&session))
        .expect("session answers while the folder check hangs");
    let created: SessionCreateResponse = decode_canonical(&bytes).expect("canonical");
    assert!(
        matches!(created, SessionCreateResponse::Ok(_)),
        "case=other call {created:?}"
    );
    world.settle();
    assert!(answer.try_recv().is_err(), "case=stuck call still pending");
}

// PJR-13: the probe's verdict decides rows 4 and 5; a check that timed
// out reports no directory and fails as invalid_folder.
#[test]
fn a_probe_without_a_directory_is_invalid_folder() {
    let dir = tempfile::tempdir().expect("data dir");
    let absent: FolderProbe = Arc::new(|_folder: PathBuf| Box::pin(async { None }) as FolderCheck);
    let mut world = World::connect(
        probed_runtime(dir.path(), None, absent, roots_of(dir.path())),
        &built_in(),
    );
    let folder = dir.path().display().to_string();
    let got = create(&mut world, "w", &folder);
    assert_eq!(
        got,
        Some(ProjectCreateResponse::Error(ProjectError::InvalidFolder)),
        "case=probe verdict"
    );
}

/// The record fields of one project in a replicated `/projects` state.
fn record_fields<'a>(state: &'a Node, id: &str) -> Option<(&'a str, &'a str, f64)> {
    let Node::Map(records) = state else {
        return None;
    };
    let Node::Object(object) = records.get(id)? else {
        return None;
    };
    let name = match object.fields.get("name") {
        Some(Node::String(name)) => name.as_str(),
        _ => return None,
    };
    let folder = match object.fields.get("folder") {
        Some(Node::String(folder)) => folder.as_str(),
        _ => return None,
    };
    let created = match object.fields.get("created") {
        Some(Node::Number(created)) => created.get(),
        _ => return None,
    };
    Some((name, folder, created))
}

fn created_id(response: Option<ProjectCreateResponse>) -> String {
    match response {
        Some(ProjectCreateResponse::Ok(id)) => id,
        other => panic!("case=create failed {other:?}"),
    }
}

// PJ-26, PJ-31, FSR-4: a folder beneath a worker root creates a project;
// the store write of PJ-39 lands before the answer, and the record serves
// with the first `created` ordinal.
#[test]
fn a_folder_beneath_a_root_creates_a_project() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let folder = canonical(dir.path()).display().to_string();
    let id = created_id(create(&mut world, "work", &folder));
    assert!(is_valid_id_encoding(&id), "case=id encoding");
    // PJ-39: the write precedes the delta, so the file holds the record
    // already when the answer arrives.
    let text = std::fs::read_to_string(dir.path().join(PRJ_STORE_FILE)).expect("store written");
    assert!(text.contains(&id), "case=store holds the id");
    assert!(text.contains("created = 1"), "case=first ordinal {text}");
    let (_, state) = replicate(&mut world);
    let got = record_fields(&state, &id).expect("record served");
    assert_eq!(got, ("work", folder.as_str(), 1.0), "case=record");
}

// PJ-31: a folder outside every root is folder_denied even when it exists.
#[test]
fn a_folder_outside_the_roots_is_denied() {
    let dir = tempfile::tempdir().expect("data dir");
    let outside = tempfile::tempdir().expect("outside dir");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let folder = canonical(outside.path()).display().to_string();
    let got = create(&mut world, "w", &folder);
    assert_eq!(
        got,
        Some(ProjectCreateResponse::Error(ProjectError::FolderDenied)),
        "case=outside"
    );
}

// PAIR-45, FSR-1: an additional configured root beside the home root opens
// its tree to creation.
#[test]
fn an_additional_root_allows_creation_beneath_it() {
    let dir = tempfile::tempdir().expect("data dir");
    let extra = tempfile::tempdir().expect("extra root");
    let homeish = tempfile::tempdir().expect("home root");
    let roots = ProjectRoots::new(
        vec![canonical(homeish.path()), canonical(extra.path())],
        Vec::new(),
    );
    let mut world = World::connect(
        probed_runtime(dir.path(), None, inline_probe(), roots),
        &built_in(),
    );
    let project_dir = extra.path().join("project");
    std::fs::create_dir(&project_dir).expect("project dir");
    let folder = canonical(&project_dir).display().to_string();
    let id = created_id(create(&mut world, "w", &folder));
    assert!(is_valid_id_encoding(&id), "case=created");
}

// FS-29, FSR-2: a symlink inside a root resolving outside it is denied,
// because containment uses the resolved object.
#[cfg(unix)]
#[test]
fn a_symlink_escaping_the_root_is_denied() {
    let dir = tempfile::tempdir().expect("data dir");
    let outside = tempfile::tempdir().expect("outside dir");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(canonical(outside.path()), &link).expect("symlink");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let got = create(&mut world, "w", &link.display().to_string());
    assert_eq!(
        got,
        Some(ProjectCreateResponse::Error(ProjectError::FolderDenied)),
        "case=symlink escape"
    );
}

// FS-28: a folder beneath the denied object is denied even inside a root.
#[test]
fn a_folder_beneath_a_denied_object_is_denied() {
    let dir = tempfile::tempdir().expect("data dir");
    let denied = dir.path().join("denied");
    std::fs::create_dir(&denied).expect("denied dir");
    let roots = ProjectRoots::new(vec![canonical(dir.path())], vec![canonical(&denied)]);
    let mut world = World::connect(
        probed_runtime(dir.path(), None, inline_probe(), roots),
        &built_in(),
    );
    let folder = canonical(&denied).display().to_string();
    let got = create(&mut world, "w", &folder);
    assert_eq!(
        got,
        Some(ProjectCreateResponse::Error(ProjectError::FolderDenied)),
        "case=denied object"
    );
}

// PJ-49, PJ-47: a byte-equal existing name is duplicate_name, while a
// differing one creates.
#[test]
fn a_duplicate_name_is_rejected_byte_exact() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let folder = canonical(dir.path()).display().to_string();
    created_id(create(&mut world, "work", &folder));
    let duplicate = create(&mut world, "work", &folder);
    assert_eq!(
        duplicate,
        Some(ProjectCreateResponse::Error(ProjectError::DuplicateName)),
        "case=exact duplicate"
    );
    let distinct = create(&mut world, "Work", &folder);
    assert!(
        matches!(distinct, Some(ProjectCreateResponse::Ok(_))),
        "case=byte distinct {distinct:?}"
    );
}

// PJ-45: creation ordinals increase per worker, normally max + 1, so deck
// ordering follows creation order.
#[test]
fn creation_ordinals_increase_per_worker() {
    let dir = tempfile::tempdir().expect("data dir");
    seed(dir.path(), dir.path());
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let folder = canonical(dir.path()).display().to_string();
    let first = created_id(create(&mut world, "one", &folder));
    let second = created_id(create(&mut world, "two", &folder));
    let (_, state) = replicate(&mut world);
    let first_created = record_fields(&state, &first).expect("first").2;
    let second_created = record_fields(&state, &second).expect("second").2;
    assert_eq!(first_created, 2.0, "case=after seeded max 1");
    assert_eq!(second_created, 3.0, "case=increasing");
    assert!(second_created > first_created, "case=order");
}

// PJ-13, PJ-41: a created project survives a restart through the store.
#[test]
fn a_created_project_survives_a_restart() {
    let dir = tempfile::tempdir().expect("data dir");
    let folder = canonical(dir.path()).display().to_string();
    let id = {
        let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
        let id = created_id(create(&mut world, "work", &folder));
        drop(world.shutdown());
        id
    };
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let (_, state) = replicate(&mut world);
    let got = record_fields(&state, &id).expect("record survived");
    assert_eq!(got, ("work", folder.as_str(), 1.0), "case=reloaded");
}

// PJ-40: a failed store write resets the action and leaves both the store
// file and `/projects` unchanged.
#[cfg(unix)]
#[test]
fn a_failed_store_write_resets_and_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("data dir");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let original = std::fs::metadata(dir.path()).expect("meta").permissions();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500))
        .expect("read-only");
    let folder = canonical(dir.path()).display().to_string();
    let got = create(&mut world, "work", &folder);
    std::fs::set_permissions(dir.path(), original).expect("restore");
    assert_eq!(got, None, "case=call reset");
    assert!(
        !dir.path().join(PRJ_STORE_FILE).exists(),
        "case=no store file"
    );
    let (_, state) = replicate(&mut world);
    assert_eq!(state, Node::Map(Default::default()), "case=unchanged");
}

// PJ-23, row 7 of PJR-9: at PRJ_MAX_PROJECTS records creation is
// bounds_exceeded.
#[test]
fn creation_at_the_project_bound_is_bounds_exceeded() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut text = String::new();
    for index in 0..lattice_workspace::PRJ_MAX_PROJECTS {
        text.push_str(&format!(
            "[[projects]]\nid = \"{:032x}\"\nname = \"p{index}\"\nfolder = \"/w\"\ncreated = {}\n",
            index,
            index + 1
        ));
    }
    std::fs::write(dir.path().join(PRJ_STORE_FILE), text).expect("seed store");
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let folder = canonical(dir.path()).display().to_string();
    let got = create(&mut world, "one-more", &folder);
    assert_eq!(
        got,
        Some(ProjectCreateResponse::Error(ProjectError::BoundsExceeded)),
        "case=at bound"
    );
}

const FS_APP: &str = "dev.lattice.fs";
const FS_RUNNER: &[u8] = include_bytes!("../../wasm-engine/fixtures/bin/fs-runner.component.wasm");
const V1_2_VIEWER: &[u8] =
    include_bytes!("../../wasm-engine/fixtures/bin/v1-2-viewer.component.wasm");

fn fs_package() -> Package {
    let manifest = r#"
id = "dev.lattice.fs"
version = "0.1.0"
api = "lattice:app@1.2.0"
instance_mode = "project"
runner = "wasm"

[[capabilities]]
name = "fs-read"
resources = ["project:src"]
"#;
    build_package(manifest, Some(FS_RUNNER.to_vec()), V1_2_VIEWER.to_vec())
        .expect("fs package builds")
}

// PJ-33, FS-7, FS-31: a project created after startup reaches the host
// project-folder map before its project-mode 1.2 fs-read instance starts.
#[test]
fn a_project_created_after_startup_binds_fs_reads() {
    let dir = tempfile::tempdir().expect("data dir");
    let root_dir = tempfile::tempdir().expect("root dir");
    let root = canonical(root_dir.path());
    std::fs::create_dir(root.join("src")).expect("mkdir");
    std::fs::write(root.join("src/a.txt"), b"hi").expect("write");
    let mut packages = built_in();
    packages.push(fs_package());
    let mut world = World::connect(
        probed_runtime(dir.path(), None, inline_probe(), roots_of(root_dir.path())),
        &packages,
    );
    world.until_provisioned(packages.len());
    let created =
        create(&mut world, "work", &root.display().to_string()).expect("project.create answers");
    let id = created_id(Some(created));
    let project = ProjectId::new(&id).expect("project id");
    let iid = scoped_iid(InstanceMode::Project, FS_APP, Some(&project));
    world.until("fs-project-instance-running", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Running)
    });
    let method = format!("app.{FS_APP}.{}.read_text", iid.as_str());
    let bytes = world
        .call(&method, b"src/a.txt".to_vec())
        .expect("intent answers");
    assert_eq!(
        decode_intent_result(&bytes),
        Ok(IntentResult::Ok),
        "case=fs-read-after-project-create"
    );
    let denied = world
        .call(&method, b"other.txt".to_vec())
        .expect("intent answers");
    assert_eq!(
        decode_intent_result(&denied),
        Ok(IntentResult::Error("denied".to_owned())),
        "case=out-of-prefix-denied"
    );
}

fn rename_project(
    world: &mut World<MemoryStore>,
    project: &str,
    name: &str,
) -> Option<ProjectRenameResponse> {
    let request = ProjectRenameRequest {
        project: project.to_owned(),
        name: name.to_owned(),
    };
    let bytes = world.call(METHOD_PROJECT_RENAME, encode_canonical(&request))?;
    Some(decode_canonical(&bytes).expect("canonical answer"))
}

fn remove_project(world: &mut World<MemoryStore>, project: &str) -> Option<ProjectRemoveResponse> {
    let request = ProjectRemoveRequest {
        project: project.to_owned(),
    };
    let bytes = world.call(METHOD_PROJECT_REMOVE, encode_canonical(&request))?;
    Some(decode_canonical(&bytes).expect("canonical answer"))
}

// PJ-34, PJ-51, PJR-9, PJR-16: project.rename checks bounds, unknown_project,
// duplicate_name across other projects, treats own current name as no-op, leaves
// folder untouched, and persists across restart.
#[test]
fn project_rename_validates_updates_and_persists() {
    let dir = tempfile::tempdir().expect("data dir");
    let proj_a = dir.path().join("a");
    let proj_b = dir.path().join("b");
    std::fs::create_dir(&proj_a).expect("mkdir a");
    std::fs::create_dir(&proj_b).expect("mkdir b");
    std::fs::write(proj_a.join("keep.txt"), b"keep").expect("marker");
    let folder_a = canonical(&proj_a).display().to_string();
    let folder_b = canonical(&proj_b).display().to_string();

    let (id_a, id_b) = {
        let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
        let id_a = created_id(create(&mut world, "alpha", &folder_a));
        let id_b = created_id(create(&mut world, "beta", &folder_b));

        // Row 1: malformed request resets.
        assert_eq!(world.call(METHOD_PROJECT_RENAME, vec![0xff]), None);
        // Row 2: overlong name -> bounds_exceeded.
        assert_eq!(
            rename_project(&mut world, &id_a, &"x".repeat(PRJ_MAX_NAME_BYTES + 1)),
            Some(ProjectRenameResponse::Error(ProjectError::BoundsExceeded))
        );
        // Row 3: invalid or absent id -> unknown_project.
        assert_eq!(
            rename_project(&mut world, "not-an-id", "gamma"),
            Some(ProjectRenameResponse::Error(ProjectError::UnknownProject))
        );
        assert_eq!(
            rename_project(&mut world, &"1".repeat(32), "gamma"),
            Some(ProjectRenameResponse::Error(ProjectError::UnknownProject))
        );
        // Row 4: duplicate name of another project -> duplicate_name.
        assert_eq!(
            rename_project(&mut world, &id_a, "beta"),
            Some(ProjectRenameResponse::Error(ProjectError::DuplicateName))
        );
        // PJR-16: same name on same project succeeds as no-op.
        assert_eq!(
            rename_project(&mut world, &id_a, "alpha"),
            Some(ProjectRenameResponse::Ok)
        );
        // Valid rename updates name only, keeps folder/created/id intact.
        assert_eq!(
            rename_project(&mut world, &id_a, "alpha-renamed"),
            Some(ProjectRenameResponse::Ok)
        );
        let (_, state) = replicate(&mut world);
        assert_eq!(
            record_fields(&state, &id_a),
            Some(("alpha-renamed", folder_a.as_str(), 1.0))
        );
        assert!(
            proj_a.join("keep.txt").exists(),
            "case=disk folder untouched"
        );
        drop(world.shutdown());
        (id_a, id_b)
    };

    // Persistence across reload.
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
    let (_, state) = replicate(&mut world);
    assert_eq!(
        record_fields(&state, &id_a),
        Some(("alpha-renamed", folder_a.as_str(), 1.0))
    );
    assert_eq!(
        record_fields(&state, &id_b),
        Some(("beta", folder_b.as_str(), 2.0))
    );
}

fn start_session(world: &mut World<MemoryStore>, project: &str) -> String {
    let bytes = world
        .call(
            METHOD_SESSION_CREATE,
            encode_canonical(&SessionCreateRequest {
                project: project.to_owned(),
                title: "S".to_owned(),
            }),
        )
        .expect("session answers");
    match decode_canonical(&bytes).expect("canonical") {
        SessionCreateResponse::Ok(session_id) => session_id,
        other => panic!("session create failed: {other:?}"),
    }
}

fn kill_session(world: &mut World<MemoryStore>, session: String) {
    let bytes = world
        .call(
            METHOD_SESSION_KILL,
            encode_canonical(&SessionKillRequest { session }),
        )
        .expect("kill answers");
    let resp: SessionKillResponse = decode_canonical(&bytes).expect("canonical");
    assert_eq!(resp, SessionKillResponse::Ok);
}

// PJ-52, PJ-53, PJR-15, PJ-30: project.remove rejects when any /workspace session
// references the project, succeeds after session kill, leaves the disk folder
// untouched, closes project-mode instances cleanly, and persists across reload.
#[test]
fn project_remove_enforces_has_sessions_closes_project_instances_and_persists() {
    let dir = tempfile::tempdir().expect("data dir");
    let proj_dir = dir.path().join("proj");
    std::fs::create_dir_all(proj_dir.join("src")).expect("mkdir");
    std::fs::write(proj_dir.join("src/a.txt"), b"hi").expect("marker");
    let folder = canonical(&proj_dir).display().to_string();
    let mut packages = built_in();
    packages.push(fs_package());

    let (id, scoped) = {
        let mut world = World::connect(store_runtime(dir.path(), None), &packages);
        world.until_provisioned(packages.len());
        let id = created_id(create(&mut world, "work", &folder));
        let project = ProjectId::new(&id).expect("project id");
        let scoped = scoped_iid(InstanceMode::Project, FS_APP, Some(&project));
        world.until("project-instance-running", |world| {
            world.worker.phase(&scoped) == Some(InstancePhase::Running)
        });

        for bad in ["bad", &"2".repeat(32)] {
            assert_eq!(
                remove_project(&mut world, bad),
                Some(ProjectRemoveResponse::Error(ProjectError::UnknownProject))
            );
        }

        let session_id = start_session(&mut world, &id);
        assert_eq!(
            remove_project(&mut world, &id),
            Some(ProjectRemoveResponse::Error(ProjectError::HasSessions))
        );

        kill_session(&mut world, session_id);
        assert_eq!(
            remove_project(&mut world, &id),
            Some(ProjectRemoveResponse::Ok)
        );
        world.until("project-instance-closed", |world| {
            !world.worker.has_record(&scoped)
        });
        assert!(proj_dir.join("src/a.txt").exists(), "case=disk untouched");
        let (_, state) = replicate(&mut world);
        assert_eq!(record_fields(&state, &id), None, "case=removed from stream");
        drop(world.shutdown());
        (id, scoped)
    };

    let mut world = World::connect(store_runtime(dir.path(), None), &packages);
    let (_, state) = replicate(&mut world);
    assert_eq!(record_fields(&state, &id), None, "case=stays removed");
    assert!(!world.worker.has_record(&scoped));
}
