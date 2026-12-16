//! Async 1.3.0 fs/net capability integration tests over the checked-in
//! async fixture component and real tokio providers.

#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lattice_app_runtime::{PolicyFsHost, PolicyNetHost, TokioFsProvider, TokioNetProvider};
use lattice_wasm_engine::{
    AsyncFsFile, AsyncFsHost, AsyncNetHost, AsyncRunnerGrants, AsyncRunnerInstance,
    AsyncWasmEngine, BoxFuture, EngineLimits, RawFsProvider, UnavailableProcessHost,
    WasmEngineError,
};
use lattice_wasm_runtime::{
    AccessMode, CapabilityResource, DirListing, FsEntry, FsError, OpenMode, RemoveMode,
    ResourceLevel,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ASYNC_RUNNER: &[u8] =
    include_bytes!("../../wasm-engine/fixtures/bin/async-runner.component.wasm");

fn fs_resource(level: ResourceLevel, target: &str, access: AccessMode) -> CapabilityResource {
    CapabilityResource::try_new("fs", level, target.to_owned(), access).expect("valid fs resource")
}

fn net_resource(level: ResourceLevel, target: &str, access: AccessMode) -> CapabilityResource {
    CapabilityResource::try_new("net", level, target.to_owned(), access)
        .expect("valid net resource")
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().expect("canonical path")
}

fn engine(limits: EngineLimits) -> AsyncWasmEngine {
    AsyncWasmEngine::new(limits).expect("async engine")
}

async fn new_instance<F, N>(engine: &AsyncWasmEngine, fs: F, net: N) -> AsyncRunnerInstance
where
    F: AsyncFsHost + 'static,
    N: AsyncNetHost + 'static,
{
    let compiled = engine
        .compile_runner_v1_3(ASYNC_RUNNER, AsyncRunnerGrants::fs().with_net())
        .expect("compiles");
    let mut instance = compiled
        .instantiate(UnavailableProcessHost, fs, net)
        .await
        .expect("instantiates");
    instance.init(b"").await.expect("init");
    instance.state().await.expect("state");
    instance.start_transaction_succeeded().expect("start tx");
    instance
}

async fn query(instance: &mut AsyncRunnerInstance, method: &str, payload: &[u8]) -> Vec<u8> {
    let response = instance
        .query(method, payload)
        .await
        .expect("query succeeds");
    instance.state().await.expect("post-query state");
    instance.finish_query_transaction().expect("finish query");
    response
}

async fn intent_result(
    instance: &mut AsyncRunnerInstance,
    method: &str,
    payload: &[u8],
) -> Result<Vec<u8>, WasmEngineError> {
    let response = instance.intent(method, payload).await;
    if response.is_ok() {
        instance.state().await.expect("post-intent state");
        instance.finish_intent_transaction().expect("finish intent");
        Ok(query(instance, "last", b"").await)
    } else {
        if !instance.is_dead() {
            if instance.state().await.is_err() {
                // Instance died while reading the post-error state.
            }
            if instance.abort_intent_transaction().is_err() {
                // The transaction boundary was already closed by a trap.
            }
        }
        Err(response.expect_err("checked error"))
    }
}

async fn intent_op(instance: &mut AsyncRunnerInstance, method: &str, payload: &[u8]) -> Vec<u8> {
    intent_result(instance, method, payload)
        .await
        .expect("intent operation succeeds")
}

fn remove_payload(path: &str, permanent: bool) -> Vec<u8> {
    let mut out = path.as_bytes().to_vec();
    out.push(0);
    out.push(if permanent { b'1' } else { b'0' });
    out
}

fn nul_join(parts: &[&str]) -> Vec<u8> {
    parts.join("\0").into_bytes()
}

struct ProjectFixture {
    root: TempDir,
    denied: TempDir,
}

impl ProjectFixture {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().expect("project tempdir"),
            denied: tempfile::tempdir().expect("denied tempdir"),
        }
    }

    fn root(&self) -> PathBuf {
        canonical(self.root.path())
    }

    fn denied_path(&self) -> PathBuf {
        canonical(self.denied.path())
    }
}

fn policy_fs(
    fixture: &ProjectFixture,
    resources: Vec<CapabilityResource>,
    project_bound: bool,
) -> PolicyFsHost<TokioFsProvider> {
    let root = project_bound.then(|| fixture.root());
    let denied = vec![fixture.root().join("blocked"), fixture.denied_path()];
    PolicyFsHost::new(TokioFsProvider::new(denied), resources, root)
}

fn policy_net(
    resources: Vec<CapabilityResource>,
    project_bound: bool,
) -> PolicyNetHost<TokioNetProvider> {
    PolicyNetHost::new(TokioNetProvider::new(), resources, project_bound)
}

struct SlowFs {
    inner: TokioFsProvider,
    delay: Duration,
}

impl RawFsProvider for SlowFs {
    fn open(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>> {
        self.inner.open(scope, mode)
    }

    fn read_dir(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
    ) -> BoxFuture<'_, Result<DirListing, FsError>> {
        self.inner.read_dir(scope)
    }

    fn stat(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
    ) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        self.inner.stat(scope)
    }

    fn mkdir(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
        parents: bool,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        self.inner.mkdir(scope, parents)
    }

    fn rename(
        &self,
        from: lattice_wasm_engine::FsScopePath,
        to: lattice_wasm_engine::FsScopePath,
        overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        self.inner.rename(from, to, overwrite)
    }

    fn remove(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        self.inner.remove(scope, mode, if_match)
    }

    fn write_file(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>> {
        self.inner.write_file(scope, bytes, if_match)
    }

    fn read_text(
        &self,
        scope: lattice_wasm_engine::FsScopePath,
    ) -> BoxFuture<'_, Result<String, FsError>> {
        let delay = self.delay;
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            self.inner.read_text(scope).await
        })
    }
}

#[tokio::test]
async fn async_fs_guest_futures_open_write_seek_read_and_text() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let mut instance = new_instance(
        &engine,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    assert_eq!(
        intent_op(&mut instance, "open_rw", b"rw.txt").await,
        b"ello".to_vec()
    );
    assert_eq!(
        query(&mut instance, "read_text", b"rw.txt").await,
        b"hello".to_vec()
    );
    assert_eq!(
        std::fs::read(fixture.root().join("rw.txt")).expect("host read"),
        b"hello"
    );
}

#[tokio::test]
async fn async_fs_atomic_write_etag_and_if_match() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "docs",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let mut instance = new_instance(
        &engine,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    std::fs::create_dir(fixture.root().join("docs")).expect("mkdir docs");
    let first = intent_op(&mut instance, "write_file", b"docs/a.txt\0one\0").await;
    let first = String::from_utf8(first).expect("utf8");
    let etag = first.strip_prefix("ok:").expect("write ok").to_owned();
    assert!(!etag.is_empty());
    assert_eq!(
        query(&mut instance, "read_text", b"docs/a.txt").await,
        b"one".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "write_file", b"docs/a.txt\0two\0wrong").await,
        b"err:changed".to_vec()
    );
    let payload = format!("docs/a.txt\0two\0{etag}");
    let second = intent_op(&mut instance, "write_file", payload.as_bytes()).await;
    assert!(String::from_utf8(second).expect("utf8").starts_with("ok:"));
    assert_eq!(
        query(&mut instance, "read_text", b"docs/a.txt").await,
        b"two".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "write_file", b"other/x\0nope\0").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "write_file", b"docs2/x\0nope\0").await,
        b"err:denied".to_vec()
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "one table of metadata operations and their typed errors"
)]
#[tokio::test]
async fn async_fs_metadata_operations_and_errors() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let mut instance = new_instance(
        &engine,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    assert_eq!(
        intent_op(&mut instance, "mkdir", b"dir/sub/parents").await,
        b"ok"
    );
    let stat = query(&mut instance, "stat", b"dir/sub").await;
    assert!(
        String::from_utf8(stat)
            .expect("utf8")
            .starts_with("ok:sub|dir|")
    );
    assert_eq!(
        query(&mut instance, "read_dir", b"dir").await,
        b"ok:1|false"
    );
    std::fs::write(fixture.root().join("dir/sub/f.txt"), b"x").expect("write");
    assert_eq!(
        intent_op(
            &mut instance,
            "rename",
            &nul_join(&["dir/sub/f.txt", "dir/sub/g.txt", "0"])
        )
        .await,
        b"ok"
    );
    assert_eq!(
        intent_op(
            &mut instance,
            "rename",
            &nul_join(&["dir/sub/g.txt", "dir/sub/g.txt", "0"])
        )
        .await,
        b"err:exists"
    );
    assert_eq!(
        query(&mut instance, "read_text", b"nope").await,
        b"err:not_found".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload("dir", true)).await,
        b"err:not_empty"
    );
    assert_eq!(
        intent_op(
            &mut instance,
            "remove",
            &remove_payload("dir/sub/g.txt", true)
        )
        .await,
        b"ok"
    );
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload("dir/sub", true)).await,
        b"ok"
    );
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload("dir", false)).await,
        b"err:io"
    );
    assert_eq!(
        intent_op(&mut instance, "mkdir", b"dir/parents").await,
        b"err:exists"
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "one confinement scenario across global prefix, denied objects, symlinks, and root swap"
)]
#[tokio::test]
async fn async_fs_global_prefix_denied_objects_symlinks_and_root_swap() {
    let fixture = ProjectFixture::new();
    let global = tempfile::tempdir().expect("global tempdir");
    let global_canonical = canonical(global.path());
    let outside = tempfile::tempdir().expect("outside tempdir");
    std::fs::write(outside.path().join("secret.txt"), b"secret").expect("secret");
    std::fs::create_dir(fixture.root().join("blocked")).expect("blocked dir");
    std::fs::write(fixture.root().join("blocked/x.txt"), b"blocked").expect("blocked file");
    let resources = vec![
        fs_resource(ResourceLevel::Project, "", AccessMode::ReadWrite),
        fs_resource(
            ResourceLevel::Global,
            global_canonical.to_str().expect("utf8"),
            AccessMode::ReadWrite,
        ),
    ];
    let engine = engine(EngineLimits::default());
    let mut instance = new_instance(
        &engine,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    let global_file = global_canonical.join("a.txt");
    let payload = format!("{}\0global\0", global_file.to_str().expect("utf8"));
    let written = intent_op(&mut instance, "write_file", payload.as_bytes()).await;
    assert!(String::from_utf8(written).expect("utf8").starts_with("ok:"));
    assert_eq!(
        query(
            &mut instance,
            "read_text",
            global_file.to_str().expect("utf8").as_bytes()
        )
        .await,
        b"global".to_vec()
    );
    let outside_path = outside.path().join("secret.txt");
    assert_eq!(
        query(
            &mut instance,
            "read_text",
            outside_path.to_str().expect("utf8").as_bytes()
        )
        .await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        query(&mut instance, "read_text", b"blocked/x.txt").await,
        b"err:denied".to_vec()
    );
    std::os::unix::fs::symlink(outside.path(), fixture.root().join("escape")).expect("symlink");
    assert_eq!(
        query(&mut instance, "read_text", b"escape/secret.txt").await,
        b"err:denied".to_vec()
    );
    let moved = tempfile::tempdir().expect("moved");
    let root = fixture.root();
    std::fs::remove_dir_all(&root).expect("remove old root");
    std::os::unix::fs::symlink(moved.path(), &root).expect("root symlink");
    assert_eq!(
        query(&mut instance, "read_text", b"x").await,
        b"err:denied".to_vec()
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "one allow-deny matrix across levels, access modes, and project binding"
)]
#[tokio::test]
async fn async_fs_level_and_access_policy_matrix() {
    let fixture = ProjectFixture::new();
    let global = tempfile::tempdir().expect("global");
    let global_path = canonical(global.path());
    std::fs::write(global_path.join("g.txt"), b"g").expect("g");
    std::fs::write(fixture.root().join("r.txt"), b"r").expect("r");
    let resources = vec![
        fs_resource(ResourceLevel::Project, "ro", AccessMode::Read),
        fs_resource(
            ResourceLevel::Global,
            global_path.to_str().expect("utf8"),
            AccessMode::Read,
        ),
    ];
    std::fs::create_dir(fixture.root().join("ro")).expect("ro dir");
    std::fs::write(fixture.root().join("ro/a.txt"), b"a").expect("a");
    let engine = engine(EngineLimits::default());
    let mut instance = new_instance(
        &engine,
        policy_fs(&fixture, resources.clone(), true),
        policy_net(Vec::new(), true),
    )
    .await;
    assert_eq!(
        query(&mut instance, "read_text", b"ro/a.txt").await,
        b"a".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "write_file", b"ro/a.txt\0x\0").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        query(&mut instance, "write_file", b"ro/a.txt\0x\0").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        query(&mut instance, "read_text", b"r.txt").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        query(
            &mut instance,
            "read_text",
            global_path.join("g.txt").to_str().expect("utf8").as_bytes()
        )
        .await,
        b"g".to_vec()
    );
    assert_eq!(
        intent_op(
            &mut instance,
            "write_file",
            format!("{}/g.txt\0x\0", global_path.to_str().expect("utf8")).as_bytes()
        )
        .await,
        b"err:denied".to_vec()
    );
    // Without a project binding, project-level resources are unavailable.
    let mut worker = new_instance(
        &engine,
        policy_fs(&fixture, resources.clone(), false),
        policy_net(Vec::new(), false),
    )
    .await;
    assert_eq!(
        query(&mut worker, "read_text", b"ro/a.txt").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        query(
            &mut worker,
            "read_text",
            global_path.join("g.txt").to_str().expect("utf8").as_bytes()
        )
        .await,
        b"g".to_vec()
    );
}

#[tokio::test]
async fn async_net_loopback_allow_deny_and_dns_policy() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buffer = Vec::new();
        socket.read_to_end(&mut buffer).await.expect("read");
        socket.write_all(&buffer).await.expect("write");
        socket.shutdown().await.expect("shutdown");
    });
    let target = format!("127.0.0.1:{}", addr.port());
    let resources = vec![net_resource(
        ResourceLevel::Global,
        &target,
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let mut instance = new_instance(
        &engine,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources, true),
    )
    .await;
    let payload = format!("127.0.0.1\0{}\0ping", addr.port());
    assert_eq!(
        intent_op(&mut instance, "net_echo", payload.as_bytes()).await,
        b"ping".to_vec()
    );
    server.await.expect("server");

    // A different port or host is denied by the policy wrapper.
    let wrong_port = format!("127.0.0.1\0{}\0ping", addr.port().wrapping_add(1).max(1));
    assert_eq!(
        intent_op(&mut instance, "net_echo", wrong_port.as_bytes()).await,
        b"err:denied".to_vec()
    );
    let wrong_host = format!("127.0.0.2\0{}\0ping", addr.port());
    assert_eq!(
        intent_op(&mut instance, "net_echo", wrong_host.as_bytes()).await,
        b"err:denied".to_vec()
    );
}

#[tokio::test]
async fn async_net_dns_loopback_rebinding_policy_and_read_only_access() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let addr = listener.local_addr().expect("addr");
    let engine = engine(EngineLimits::default());
    let dns_target = format!("localhost:{}", addr.port());
    let resources = vec![net_resource(
        ResourceLevel::Global,
        &dns_target,
        AccessMode::ReadWrite,
    )];
    let mut instance = new_instance(
        &engine,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources, true),
    )
    .await;
    let payload = format!("localhost\0{}\0ping", addr.port());
    assert_eq!(
        intent_op(&mut instance, "net_echo", payload.as_bytes()).await,
        b"err:denied".to_vec()
    );

    // Project-level target requires a project binding; read-only access
    // allows connect but denies stream writes.
    let target = format!("127.0.0.1:{}", addr.port());
    let resources = vec![net_resource(
        ResourceLevel::Project,
        &target,
        AccessMode::Read,
    )];
    let mut unbound = new_instance(
        &engine,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources.clone(), false),
    )
    .await;
    let payload = format!("127.0.0.1\0{}\0ping", addr.port());
    assert_eq!(
        intent_op(&mut unbound, "net_echo", payload.as_bytes()).await,
        b"err:denied".to_vec()
    );
    let mut bound = new_instance(
        &engine,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources, true),
    )
    .await;
    assert_eq!(
        intent_result(&mut bound, "net_echo", payload.as_bytes()).await,
        Err(WasmEngineError::AppError("denied".to_owned()))
    );
}

#[tokio::test]
async fn async_guest_spawn_joins_concurrently_and_enforces_lifetime() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let slow_fs = PolicyFsHost::new(
        SlowFs {
            inner: TokioFsProvider::new(Vec::new()),
            delay: Duration::from_millis(80),
        },
        resources,
        Some(fixture.root()),
    );
    let mut instance = new_instance(&engine, slow_fs, policy_net(Vec::new(), true)).await;
    std::fs::write(fixture.root().join("a.txt"), b"A").expect("a");
    std::fs::write(fixture.root().join("b.txt"), b"B").expect("b");
    let started = Instant::now();
    let output = query(&mut instance, "spawn_join", b"a.txt\0b.txt").await;
    let elapsed = started.elapsed();
    assert_eq!(output, b"A|B|".to_vec());
    assert!(elapsed < Duration::from_millis(240), "elapsed={elapsed:?}");

    assert_eq!(
        query(&mut instance, "spawn_limit", b"").await,
        b"limit".to_vec()
    );
    assert_eq!(
        query(&mut instance, "spawn_detach", b"").await,
        b"spawned".to_vec()
    );
    for _ in 0..2 {
        assert_eq!(
            query(&mut instance, "poll_counter", b"").await,
            b"0".to_vec()
        );
    }
}

#[tokio::test]
async fn async_runner_wall_timeout_and_fuel_trap() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let limits = EngineLimits {
        call_time_ms: 40,
        ..EngineLimits::default()
    };
    let timeout_engine = engine(limits);
    let slow_fs = PolicyFsHost::new(
        SlowFs {
            inner: TokioFsProvider::new(Vec::new()),
            delay: Duration::from_millis(500),
        },
        resources.clone(),
        Some(fixture.root()),
    );
    let mut instance = new_instance(&timeout_engine, slow_fs, policy_net(Vec::new(), true)).await;
    let error = instance
        .query("wait_slow", b"")
        .await
        .expect_err("timeout traps");
    assert_eq!(error, WasmEngineError::Trap);
    assert!(instance.is_dead());

    let fuel_limits = EngineLimits {
        call_fuel: 100_000,
        call_time_ms: 1_000,
        ..EngineLimits::default()
    };
    let fuel_engine = engine(fuel_limits);
    let mut trapped = new_instance(
        &fuel_engine,
        PolicyFsHost::new(
            TokioFsProvider::new(Vec::new()),
            resources,
            Some(fixture.root()),
        ),
        policy_net(Vec::new(), true),
    )
    .await;
    let error = trapped.query("loop", b"").await.expect_err("fuel traps");
    assert_eq!(error, WasmEngineError::Trap);
    assert!(trapped.is_dead());
}
