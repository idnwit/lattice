//! Async 1.3.0 fs/net capability integration tests over the checked-in
//! async fixture component and real tokio providers.

#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use lattice_app_runtime::{PolicyFsHost, PolicyNetHost, TokioFsProvider, TokioNetProvider};
use lattice_wasm_engine::{
    AsyncFsFile, AsyncFsHost, AsyncNetHost, AsyncRunnerGrants, AsyncRunnerInstance,
    AsyncWasmEngine, BoxFuture, CompiledAsyncRunner, EngineLimits, FsScopePath, RawFsProvider,
    UnavailableProcessHost, WasmEngineError,
};
use lattice_wasm_runtime::{
    AccessMode, CapabilityResource, DirListing, FsEntry, FsError, FsUsage,
    MAX_TRANSFER_CHUNK_BYTES, OpenMode, RelPath, RemoveMode, ResourceLevel,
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

fn compile(engine: &AsyncWasmEngine) -> CompiledAsyncRunner {
    engine
        .compile_runner_v1_3(ASYNC_RUNNER, AsyncRunnerGrants::fs().with_net())
        .expect("compiles")
}

async fn new_instance<F, N>(compiled: &CompiledAsyncRunner, fs: F, net: N) -> AsyncRunnerInstance
where
    F: AsyncFsHost + 'static,
    N: AsyncNetHost + 'static,
{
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

#[expect(
    clippy::disallowed_types,
    reason = "integration test barrier proves spawned guest reads run concurrently"
)]
struct SlowFs {
    inner: TokioFsProvider,
    delay: Duration,
    file_delay: Duration,
    wait_barrier: Option<Arc<tokio::sync::Barrier>>,
}

struct SlowFile {
    inner: Box<dyn AsyncFsFile>,
    delay: Duration,
}

impl AsyncFsFile for SlowFile {
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>> {
        let delay = self.delay;
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            self.inner.read(max_bytes).await
        })
    }

    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        self.inner.write(bytes)
    }

    fn seek(
        &mut self,
        offset: i64,
        whence: lattice_wasm_runtime::SeekWhence,
    ) -> BoxFuture<'_, Result<u64, FsError>> {
        self.inner.seek(offset, whence)
    }

    fn stat(&mut self) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        self.inner.stat()
    }
}

impl RawFsProvider for SlowFs {
    fn open(
        &self,
        scope: FsScopePath,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>> {
        let delay = self.file_delay;
        let inner = self.inner.open(scope, mode);
        Box::pin(async move {
            let file = inner.await?;
            Ok(Box::new(SlowFile { inner: file, delay }) as Box<dyn AsyncFsFile>)
        })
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

    fn read_text(&self, scope: FsScopePath) -> BoxFuture<'_, Result<String, FsError>> {
        let delay = self.delay;
        let barrier = self.wait_barrier.clone();
        Box::pin(async move {
            if let Some(barrier) = barrier {
                barrier.wait().await;
            }
            tokio::time::sleep(delay).await;
            self.inner.read_text(scope).await
        })
    }

    fn statvfs(&self, scope: FsScopePath) -> BoxFuture<'_, Result<FsUsage, FsError>> {
        self.inner.statvfs(scope)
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
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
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
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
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
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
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
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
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
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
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
        &compiled,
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
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources, true),
    )
    .await;
    let payload = format!("127.0.0.1\0{}\0ping", addr.port());
    assert_eq!(
        intent_op(&mut instance, "net_echo", payload.as_bytes()).await,
        b"ping".to_vec()
    );
    assert_eq!(
        query(&mut instance, "net_echo", payload.as_bytes()).await,
        b"err:denied".to_vec()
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
    let compiled = compile(&engine);
    let dns_target = format!("localhost:{}", addr.port());
    let resources = vec![net_resource(
        ResourceLevel::Global,
        &dns_target,
        AccessMode::ReadWrite,
    )];
    let mut instance = new_instance(
        &compiled,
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
        &compiled,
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
        &compiled,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources, true),
    )
    .await;
    assert_eq!(
        intent_result(&mut bound, "net_echo", payload.as_bytes()).await,
        Err(WasmEngineError::AppError("denied".to_owned()))
    );
}

#[expect(
    clippy::disallowed_types,
    reason = "integration test barrier proves spawned guest reads run concurrently"
)]
#[tokio::test]
async fn async_guest_spawn_joins_concurrently_and_enforces_lifetime() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let slow_fs = PolicyFsHost::new(
        SlowFs {
            inner: TokioFsProvider::new(Vec::new()),
            delay: Duration::from_millis(80),
            file_delay: Duration::ZERO,
            wait_barrier: Some(Arc::new(tokio::sync::Barrier::new(2))),
        },
        resources,
        Some(fixture.root()),
    );
    let mut instance = new_instance(&compiled, slow_fs, policy_net(Vec::new(), true)).await;
    std::fs::write(fixture.root().join("a.txt"), b"A").expect("a");
    std::fs::write(fixture.root().join("b.txt"), b"B").expect("b");
    let output = query(&mut instance, "spawn_join", b"a.txt\0b.txt").await;
    assert_eq!(output, b"A|B|".to_vec());

    assert_eq!(
        query(&mut instance, "spawn_limit", b"").await,
        b"limit".to_vec()
    );
    assert_eq!(
        query(&mut instance, "spawn_detach", b"").await,
        b"spawned".to_vec()
    );
    assert_eq!(
        query(&mut instance, "spawn_cancel", b"").await,
        b"cancelled".to_vec()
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
    let timeout_compiled = compile(&timeout_engine);
    let slow_fs = PolicyFsHost::new(
        SlowFs {
            inner: TokioFsProvider::new(Vec::new()),
            delay: Duration::from_millis(500),
            file_delay: Duration::ZERO,
            wait_barrier: None,
        },
        resources.clone(),
        Some(fixture.root()),
    );
    let mut instance = new_instance(&timeout_compiled, slow_fs, policy_net(Vec::new(), true)).await;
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
    let fuel_compiled = compile(&fuel_engine);
    let mut trapped = new_instance(
        &fuel_compiled,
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

#[expect(
    clippy::too_many_lines,
    reason = "one table of exact-file scope, root removal refusal, and component-aware prefixes"
)]
#[tokio::test]
async fn async_fs_exact_file_scope_root_removal_and_component_prefixes() {
    let fixture = ProjectFixture::new();
    let root = fixture.root();
    std::fs::write(root.join("exact.txt"), b"E").expect("exact");
    std::fs::create_dir(root.join("blocked")).expect("blocked");
    std::fs::write(root.join("blocked/x.txt"), b"hidden").expect("blocked file");
    std::fs::write(root.join("blocked.txt"), b"sibling").expect("sibling");
    std::fs::create_dir(root.join("sub")).expect("sub");
    let global = tempfile::tempdir().expect("global");
    let global_root = canonical(global.path());
    std::fs::write(global_root.join("gfile.txt"), b"G").expect("global file");
    let global_file = global_root.join("gfile.txt");
    let resources = vec![
        fs_resource(ResourceLevel::Project, "", AccessMode::ReadWrite),
        fs_resource(ResourceLevel::Project, "exact.txt", AccessMode::ReadWrite),
        fs_resource(ResourceLevel::Project, "sub", AccessMode::ReadWrite),
        fs_resource(
            ResourceLevel::Global,
            global_file.to_str().expect("utf8"),
            AccessMode::ReadWrite,
        ),
    ];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    let stat = String::from_utf8(query(&mut instance, "stat", b"exact.txt").await).expect("utf8");
    assert!(stat.starts_with("ok:exact.txt|file|"), "{stat}");
    assert_eq!(
        query(&mut instance, "read_text", b"exact.txt").await,
        b"E".to_vec()
    );
    let written = intent_op(&mut instance, "write_file", b"exact.txt\0Z\0").await;
    assert!(String::from_utf8(written).expect("utf8").starts_with("ok:"));
    assert_eq!(std::fs::read(root.join("exact.txt")).expect("host"), b"Z");
    assert_eq!(
        intent_op(&mut instance, "open_rw", b"exact.txt").await,
        b"ello".to_vec()
    );
    assert_eq!(
        std::fs::read(root.join("exact.txt")).expect("host"),
        b"hello"
    );
    let prefix = String::from_utf8(query(&mut instance, "stat", b"sub").await).expect("utf8");
    assert!(prefix.starts_with("ok:sub|dir|"), "{prefix}");
    assert_eq!(
        query(&mut instance, "read_text", b"blocked.txt").await,
        b"sibling".to_vec()
    );
    assert_eq!(
        query(&mut instance, "read_text", b"blocked/x.txt").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload("", true)).await,
        b"err:denied"
    );
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload("sub", true)).await,
        b"err:denied"
    );
    assert!(root.exists() && root.join("sub").exists());
    let global_stat = String::from_utf8(
        query(
            &mut instance,
            "stat",
            global_file.to_str().expect("utf8").as_bytes(),
        )
        .await,
    )
    .expect("utf8");
    assert!(
        global_stat.starts_with("ok:gfile.txt|file|"),
        "{global_stat}"
    );
    assert_eq!(
        query(
            &mut instance,
            "read_text",
            global_file.to_str().expect("utf8").as_bytes()
        )
        .await,
        b"G".to_vec()
    );
    let global_path = global_file.to_str().expect("utf8");
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload(global_path, true)).await,
        b"err:denied"
    );
    assert!(global_file.exists());
}

#[expect(
    clippy::too_many_lines,
    reason = "one terminal symlink scenario across stat, rename, remove, and write-file"
)]
#[tokio::test]
async fn async_fs_terminal_symlink_operations_and_write_symlink_target() {
    let fixture = ProjectFixture::new();
    let root = fixture.root();
    std::fs::write(root.join("target.txt"), b"abc").expect("target");
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    std::os::unix::fs::symlink("target.txt", root.join("link.txt")).expect("symlink");
    let stat = String::from_utf8(query(&mut instance, "stat", b"link.txt").await).expect("utf8");
    assert!(stat.starts_with("ok:link.txt|symlink|"), "{stat}");
    assert_eq!(
        intent_op(&mut instance, "write_file", b"link.txt\0new\0").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        std::fs::read(root.join("target.txt")).expect("target"),
        b"abc"
    );
    assert_eq!(
        intent_op(
            &mut instance,
            "rename",
            &nul_join(&["link.txt", "renamed.txt", "0"])
        )
        .await,
        b"ok"
    );
    assert!(
        std::fs::symlink_metadata(root.join("renamed.txt"))
            .expect("meta")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(root.join("target.txt")).expect("target"),
        b"abc"
    );
    assert_eq!(
        intent_op(
            &mut instance,
            "remove",
            &remove_payload("renamed.txt", true)
        )
        .await,
        b"ok"
    );
    assert!(!root.join("renamed.txt").exists());
    assert_eq!(
        std::fs::read(root.join("target.txt")).expect("target"),
        b"abc"
    );
    std::os::unix::fs::symlink("target.txt", root.join("link2.txt")).expect("symlink2");
    assert_eq!(
        intent_op(&mut instance, "remove", &remove_payload("link2.txt", true)).await,
        b"ok"
    );
    assert!(!root.join("link2.txt").exists());
    assert_eq!(
        std::fs::read(root.join("target.txt")).expect("target"),
        b"abc"
    );
}

#[tokio::test]
async fn async_fs_negative_seek_and_query_write_only_seek_denial() {
    let fixture = ProjectFixture::new();
    let root = fixture.root();
    std::fs::write(root.join("seek.txt"), b"abcdef").expect("seek file");
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    assert_eq!(
        query(&mut instance, "seek", b"seek.txt\0-1\0start").await,
        b"err:io".to_vec()
    );
    assert_eq!(
        query(&mut instance, "seek", b"seek.txt\0-2\0end").await,
        b"ok:4".to_vec()
    );
    assert_eq!(
        query(&mut instance, "seek", b"seek.txt\0-1\0current").await,
        b"err:io".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "open_write_hold", b"held.txt").await,
        b"ok"
    );
    assert_eq!(
        query(&mut instance, "seek_held", b"").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "zero_read", b"held.txt\0write").await,
        b"err:denied".to_vec()
    );
    assert_eq!(
        intent_op(&mut instance, "zero_read", b"seek.txt").await,
        b"ok".to_vec()
    );
}

#[tokio::test]
async fn async_handle_cancel_concurrent_and_provider_chunk_limits() {
    let fixture = ProjectFixture::new();
    let root = fixture.root();
    std::fs::write(root.join("a.txt"), b"abcdef").expect("a");
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let slow_fs = PolicyFsHost::new(
        SlowFs {
            inner: TokioFsProvider::new(Vec::new()),
            delay: Duration::ZERO,
            file_delay: Duration::from_millis(120),
            wait_barrier: None,
        },
        resources,
        Some(root.clone()),
    );
    let mut instance = new_instance(&compiled, slow_fs, policy_net(Vec::new(), true)).await;
    assert_eq!(
        query(&mut instance, "concurrent_handle", b"a.txt").await,
        b"ok:1|err:denied".to_vec()
    );
    assert_eq!(
        query(&mut instance, "cancel_handle", b"a.txt").await,
        b"err:denied".to_vec()
    );
    let provider = TokioFsProvider::new(Vec::new());
    let scope = FsScopePath::try_new_named(
        root,
        RelPath::try_new("a.txt").expect("rel"),
        "a.txt".into(),
    )
    .expect("scope");
    let mut file = provider.open(scope, OpenMode::Read).await.expect("open");
    let too_many = MAX_TRANSFER_CHUNK_BYTES as u64 + 1;
    assert!(matches!(file.read(too_many).await, Err(FsError::TooLarge)));
    assert!(matches!(
        file.write(vec![0_u8; MAX_TRANSFER_CHUNK_BYTES + 1]).await,
        Err(FsError::TooLarge)
    ));
}

#[tokio::test]
async fn async_export_future_drop_marks_instance_dead_and_refuses_later_calls() {
    let fixture = ProjectFixture::new();
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let slow_fs = PolicyFsHost::new(
        SlowFs {
            inner: TokioFsProvider::new(Vec::new()),
            delay: Duration::from_millis(500),
            file_delay: Duration::ZERO,
            wait_barrier: None,
        },
        resources,
        Some(fixture.root()),
    );
    let mut instance = new_instance(&compiled, slow_fs, policy_net(Vec::new(), true)).await;
    let timed =
        tokio::time::timeout(Duration::from_millis(30), instance.query("wait_slow", b"")).await;
    assert!(timed.is_err(), "query should remain pending when dropped");
    assert!(instance.is_dead());
    assert!(matches!(
        instance.query("counter", b"").await,
        Err(WasmEngineError::Dead)
    ));
}

#[tokio::test]
async fn async_net_bracketed_ipv6_literal_connects() {
    let listener = tokio::net::TcpListener::bind("[::1]:0")
        .await
        .expect("ipv6 listener");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buffer = Vec::new();
        socket.read_to_end(&mut buffer).await.expect("read");
        socket.write_all(&buffer).await.expect("write");
        socket.shutdown().await.expect("shutdown");
    });
    let target = format!("[::1]:{}", addr.port());
    let resources = vec![net_resource(
        ResourceLevel::Global,
        &target,
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
        PolicyFsHost::new(TokioFsProvider::new(Vec::new()), Vec::new(), None),
        policy_net(resources, true),
    )
    .await;
    let payload = format!("[::1]\0{}\0ping", addr.port());
    assert_eq!(
        intent_op(&mut instance, "net_echo", payload.as_bytes()).await,
        b"ping".to_vec()
    );
    server.await.expect("server");
}

#[tokio::test]
async fn async_handle_rechecks_path_across_symlink_swap_and_denied_target() {
    let fixture = ProjectFixture::new();
    let root = fixture.root();
    std::fs::write(root.join("held.txt"), b"one").expect("held");
    std::fs::write(root.join("decoy.txt"), b"two").expect("decoy");
    std::fs::create_dir(root.join("blocked")).expect("blocked");
    std::fs::write(root.join("blocked/x.txt"), b"hidden").expect("hidden");
    let resources = vec![fs_resource(
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    let engine = engine(EngineLimits::default());
    let compiled = compile(&engine);
    let mut instance = new_instance(
        &compiled,
        policy_fs(&fixture, resources, true),
        policy_net(Vec::new(), true),
    )
    .await;
    assert_eq!(
        intent_op(&mut instance, "open_read_hold", b"held.txt").await,
        b"ok"
    );
    assert_eq!(
        query(&mut instance, "read_held", b"").await,
        b"ok:one".to_vec()
    );
    std::fs::remove_file(root.join("held.txt")).expect("remove");
    std::os::unix::fs::symlink("decoy.txt", root.join("held.txt")).expect("swap symlink");
    assert_eq!(
        query(&mut instance, "read_held", b"").await,
        b"err:denied".to_vec()
    );
    std::fs::remove_file(root.join("held.txt")).expect("remove swap");
    std::os::unix::fs::symlink("blocked/x.txt", root.join("held.txt")).expect("denied symlink");
    assert_eq!(
        query(&mut instance, "read_held", b"").await,
        b"err:denied".to_vec()
    );
}
