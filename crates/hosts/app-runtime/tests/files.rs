//! End-to-end runtime test for the built-in read-only `dev.lattice.files`
//! project-mode app (`docs/specs/apps/03-files-manager.md`).
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic integration test harness failures are test failures"
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{World, built_in, runtime};
use lattice_app_host::{InstancePhase, ProjectId, scoped_iid};
use lattice_app_package::{InstanceMode, Package};
use lattice_app_runtime::{
    FolderCheck, FolderProbe, ProjectRoots, ProjectStore, StateSchema, WorkerRuntime, canonical_dir,
};
use lattice_files_common::{
    FilesState, FsEntryKind, KEY_HEADER, KEY_REFRESH, KEY_TOOLS, METHOD_COLLAPSE, METHOD_EXPAND,
    METHOD_REFRESH, METHOD_SELECT, decode_files_state, encode_files_state, files_registry,
};
use lattice_files_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, VIEWER_COMPONENT};
use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sync_channel::{ReplicaLink, open_replica_channel};
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_sync_state::encode_node;
use lattice_view_tree::{TreeDecode, decode_tree, partition_surfaces};
use lattice_wasm_engine::{EngineLimits, ViewerGrants, ViewerHost, WasmEngine};
use lattice_wasm_runtime::{IntentResult, RenderEnv, decode_intent_result};
use lattice_workspace::{
    InstanceId, METHOD_PROJECT_CREATE, ProjectCreateRequest, ProjectCreateResponse,
    decode_canonical, encode_canonical, instance_state_stream_name,
};
use tokio::sync::oneshot;

struct FakeViewerHost;

impl ViewerHost for FakeViewerHost {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        Vec::new()
    }

    fn effect(&mut self, _method: &str, _payload: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().expect("canonical test dir")
}

fn files_runtime(dir: &Path, root: &Path) -> WorkerRuntime<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let store = ProjectStore::load(dir).expect("store loads");
    let probe: FolderProbe =
        Arc::new(|folder: PathBuf| Box::pin(async move { canonical_dir(&folder) }) as FolderCheck);
    let mut rt = runtime(cache);
    rt.register_schema(
        APP_ID,
        StateSchema {
            schema_version: SCHEMA_VERSION,
            registry: files_registry,
        },
    );
    rt.with_projects(
        store,
        probe,
        ProjectRoots::new(vec![canonical(root)], Vec::new()),
    )
    .expect("projects registered")
}

fn create_project(world: &mut World<MemoryStore>, name: &str, folder: &Path) -> ProjectId {
    let request = ProjectCreateRequest {
        name: name.to_owned(),
        folder: canonical(folder).display().to_string(),
    };
    let bytes = world
        .call(METHOD_PROJECT_CREATE, encode_canonical(&request))
        .expect("project.create answers");
    let response: ProjectCreateResponse = decode_canonical(&bytes).expect("canonical response");
    let ProjectCreateResponse::Ok(id) = response else {
        panic!("expected ProjectCreateResponse::Ok, got {response:?}");
    };
    ProjectId::new(&id).expect("project id")
}

fn open_files_replica(world: &mut World<MemoryStore>, iid: &InstanceId) -> (Replica, ReplicaLink) {
    let mut replica = Replica::new(ReplicaConfig {
        stream: instance_state_stream_name(iid),
        schema_version: SCHEMA_VERSION,
        registry: files_registry(),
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
        if let Some(link_ref) = link.as_mut() {
            link_ref.pump(&mut replica);
        }
        if replica.phase() == Phase::Live {
            return (replica, link.expect("link"));
        }
    }
    panic!("files replica never went live");
}

fn wait_state(
    world: &mut World<MemoryStore>,
    replica: &mut Replica,
    link: &mut ReplicaLink,
    mut pred: impl FnMut(&FilesState) -> bool,
) -> FilesState {
    for _ in 0..common::MAX_STEPS {
        world.step();
        link.pump(replica);
        if let Some(node) = replica.state()
            && let Ok(state) = decode_files_state(&encode_node(node))
            && pred(&state)
        {
            return state;
        }
    }
    panic!("files replica never reached expected state");
}

#[test]
fn files_project_instance_lists_expands_selects_and_renders_tools_fragment() {
    let data_dir = tempfile::tempdir().expect("data dir");
    let root_dir = tempfile::tempdir().expect("project dir");
    let project_root = canonical(root_dir.path());
    std::fs::create_dir(project_root.join("src")).expect("mkdir src");
    std::fs::write(project_root.join("src/main.rs"), b"fn main() {}\n").expect("write main.rs");
    std::fs::write(project_root.join("README.md"), b"# readme\n").expect("write README");

    let mut packages = built_in();
    packages.push(Package::decode(PACKAGE_BYTES).expect("files package"));
    let mut world = World::connect(files_runtime(data_dir.path(), &project_root), &packages);
    world.until_provisioned(packages.len());

    let project = create_project(&mut world, "repo", &project_root);
    let iid = scoped_iid(InstanceMode::Project, APP_ID, Some(&project));
    world.until("files-project-running", |w| {
        w.worker.phase(&iid) == Some(InstancePhase::Running)
    });

    let (mut replica, mut link) = open_files_replica(&mut world, &iid);
    let initial = wait_state(&mut world, &mut replica, &mut link, |s| {
        s.dirs().contains_key("")
    });
    let root_entries = &initial.dirs()[""].entries;
    assert_eq!(root_entries.len(), 2);
    assert_eq!(root_entries[0].name, "src");
    assert_eq!(root_entries[0].kind, FsEntryKind::Dir);
    assert_eq!(root_entries[1].name, "README.md");
    assert_eq!(root_entries[1].kind, FsEntryKind::File);

    let call = |w: &mut World<MemoryStore>, method: &str, payload: &[u8]| {
        let full = format!("app.{APP_ID}.{}.{method}", iid.as_str());
        let bytes = w.call(&full, payload.to_vec()).expect("intent answers");
        decode_intent_result(&bytes).expect("valid intent result")
    };

    assert_eq!(call(&mut world, METHOD_EXPAND, b"src"), IntentResult::Ok);
    assert_eq!(
        call(&mut world, METHOD_SELECT, b"src/main.rs"),
        IntentResult::Ok
    );
    let expanded = wait_state(&mut world, &mut replica, &mut link, |s| {
        s.expanded() == ["src"] && s.selected() == Some("src/main.rs")
    });
    assert_eq!(expanded.dirs()["src"].entries[0].name, "main.rs");

    assert!(matches!(
        call(&mut world, METHOD_EXPAND, b"../escape"),
        IntentResult::Error(_)
    ));

    verify_viewer_fragment(&expanded, &iid, &project);

    assert_eq!(call(&mut world, METHOD_COLLAPSE, b"src"), IntentResult::Ok);
    let collapsed = wait_state(&mut world, &mut replica, &mut link, |s| {
        s.expanded().is_empty() && !s.dirs().contains_key("src")
    });
    assert!(collapsed.dirs().contains_key(""));
}

fn verify_viewer_fragment(state: &FilesState, iid: &InstanceId, project: &ProjectId) {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let compiled = engine
        .compile_viewer_v1_2(
            VIEWER_COMPONENT,
            ViewerGrants::from_manifest(1, 2, 0, 0, true),
        )
        .expect("viewer compiles");
    let mut viewer = compiled
        .instantiate(FakeViewerHost)
        .expect("viewer instantiates");
    viewer
        .load(&encode_files_state(state))
        .expect("viewer load");
    let tree_bytes = viewer
        .render(&RenderEnv {
            instance: iid.as_str().to_owned(),
            project: Some(project.as_str().to_owned()),
            focused_instance: None,
            focused_project: Some(project.as_str().to_owned()),
        })
        .expect("viewer render");
    let TreeDecode::Accepted(tree) = decode_tree(&tree_bytes) else {
        panic!("expected accepted view tree");
    };
    let partition = partition_surfaces(&tree).expect("partition");
    assert!(partition.tools.contains(&KEY_TOOLS.to_owned()));
    assert!(partition.tools.contains(&KEY_HEADER.to_owned()));
    assert!(partition.tools.contains(&KEY_REFRESH.to_owned()));

    let refresh_event = encode_event(&InputEventRecord {
        key: KEY_REFRESH.to_owned(),
        event: InputEvent::Press,
    });
    let actions = viewer.handle(&refresh_event).expect("viewer handle");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method, METHOD_REFRESH);
}
