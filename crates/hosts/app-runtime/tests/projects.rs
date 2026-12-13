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
use lattice_app_runtime::{
    FolderCheck, FolderProbe, PRJ_STORE_FILE, PRJ_STORE_MAX_BYTES, ProjectStore, WorkerRuntime,
    canonical_dir,
};
use lattice_app_service::Entropy;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sample_package::APP_ID;
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_sync_state::Node;
use lattice_workspace::{
    InstanceCreateResponse, METHOD_PROJECT_CREATE, METHOD_SESSION_CREATE, PRJ_MAX_NAME_BYTES,
    PROJECTS_STREAM, ProjectCreateRequest, ProjectCreateResponse, ProjectError,
    SessionCreateRequest, SessionCreateResponse, decode_canonical, encode_canonical,
    projects_registry_v1,
};
use tokio::sync::oneshot;

/// The project the seeded store holds.
const STORED: &str = "0123456789abcdef0123456789abcdef";

/// Writes a store holding [`STORED`] at `folder`.
fn seed(dir: &Path, folder: &Path) {
    let text = format!(
        "[[projects]]\nid = \"{STORED}\"\nname = \"work\"\nfolder = \"{}\"\n",
        folder.display()
    );
    std::fs::write(dir.join(PRJ_STORE_FILE), text).expect("seed store");
}

/// The filesystem probe, run inline: tests have no blocking pool.
fn inline_probe() -> FolderProbe {
    Arc::new(|folder: PathBuf| Box::pin(async move { canonical_dir(&folder) }) as FolderCheck)
}

fn store_runtime(dir: &Path, entropy: Option<Entropy>) -> WorkerRuntime<MemoryStore> {
    probed_runtime(dir, entropy, inline_probe())
}

fn probed_runtime(
    dir: &Path,
    entropy: Option<Entropy>,
    probe: FolderProbe,
) -> WorkerRuntime<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let store = ProjectStore::load(dir).expect("store loads");
    let runtime = match entropy {
        Some(entropy) => runtime_with_entropy(cache, entropy),
        None => runtime(cache),
    };
    runtime
        .with_projects(store, probe)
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
            format!("[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"/w\"\nextra = 1\n"),
        ),
        (
            "relative_folder",
            format!("[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"w\"\n"),
        ),
        (
            "bad_id",
            "[[projects]]\nid = \"XYZ\"\nname = \"w\"\nfolder = \"/w\"\n".to_owned(),
        ),
        (
            "duplicate_id",
            format!(
                "[[projects]]\nid = \"{STORED}\"\nname = \"a\"\nfolder = \"/a\"\n[[projects]]\nid = \"{STORED}\"\nname = \"b\"\nfolder = \"/b\"\n"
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
    let record = format!("[[projects]]\nid = \"{STORED}\"\nname = \"w\"\nfolder = \"/w\"\n");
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

// PJR-9: rows in ascending order, first failure wins; PJ-31 refuses every
// folder until the FS-10 worker roots are defined.
#[test]
fn project_create_checks_its_rows_in_order() {
    let dir = tempfile::tempdir().expect("data dir");
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").expect("file");
    let folder = dir.path().display().to_string();
    let mut world = World::connect(store_runtime(dir.path(), None), &built_in());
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
    let mut world = World::connect(probed_runtime(dir.path(), None, stuck), &built_in());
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
    let mut world = World::connect(probed_runtime(dir.path(), None, absent), &built_in());
    let folder = dir.path().display().to_string();
    let got = create(&mut world, "w", &folder);
    assert_eq!(
        got,
        Some(ProjectCreateResponse::Error(ProjectError::InvalidFolder)),
        "case=probe verdict"
    );
}
