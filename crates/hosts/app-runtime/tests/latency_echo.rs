//! Echo latency benchmark: a real in-process `latticed-proc`, the
//! `dev.lattice.echo` runner spawning raw-PTY `cat`, a real `DeckSession`
//! with compiled viewers, and the worker runtime — the full deck-to-process
//! round trip over an in-process reliable connection. Each sample submits
//! one `Submit` event through the viewer and times until the echoed marker
//! reaches the rendered view tree.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic benchmark harness failures are test failures"
)]

mod common;

use std::collections::BTreeSet;
use std::io::Write as _;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use common::{PROJECT, World};
use lattice_app_host::InstancePhase;
use lattice_app_package::Package;
use lattice_app_runtime::{InstanceStore, StateSchema, WorkerRuntime, WorkspaceStore};
use lattice_deck_model::{ShellInput, ShellSurface, ViewerInput};
use lattice_deck_session::InputOutcome;
use lattice_echo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, echo_registry};
use lattice_input_events::InputEvent;
use lattice_package_cache::{FsStore, PackageCache};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::{
    InstanceCreateResponse, InstanceId, METHOD_PLACEMENT_ATTACH, METHOD_SESSION_CREATE,
    METHOD_TAB_CREATE, PlacementAttachRequest, PlacementAttachResponse, SessionCreateRequest,
    SessionCreateResponse, TabCreateRequest, TabCreateResponse,
};

/// Process daemons in one test binary reap with `waitpid(-1)`; serialize the
/// in-process daemon cases (same guard as `process_wiring`).
#[expect(
    clippy::disallowed_types,
    reason = "serialize in-process waitpid(-1) daemon tests; no production code"
)]
static TEST_DAEMON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial_daemon() -> std::sync::MutexGuard<'static, ()> {
    TEST_DAEMON_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// In-process process daemon on a temp socket; stops via the stop channel.
struct ProcDaemon {
    socket: PathBuf,
    trigger: Option<std::os::unix::net::UnixStream>,
    handle: Option<JoinHandle<()>>,
}

impl ProcDaemon {
    fn start(dir: &Path) -> Self {
        let runtime = dir.join("run");
        std::fs::create_dir_all(&runtime).expect("runtime dir");
        let socket = runtime.join("proc.sock");
        let listener = UnixListener::bind(&socket).expect("bind proc socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let (stop, trigger) = lattice_proc_daemon::stop_channel().expect("stop channel");
        let handle = thread::spawn(move || {
            if lattice_proc_daemon::run_server(listener, stop).is_err() {
                // The test observes a failed server through its socket.
            }
        });
        Self {
            socket,
            trigger: Some(trigger),
            handle: Some(handle),
        }
    }

    fn stop(&mut self) {
        if let Some(mut trigger) = self.trigger.take()
            && trigger.write_all(&[1]).is_err()
        {
            // Best effort: the server may already be gone.
        }
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            // Server thread panicked; the test observes it through the socket.
        }
    }
}

impl Drop for ProcDaemon {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Harness {
    dir: tempfile::TempDir,
    daemon: ProcDaemon,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let daemon = ProcDaemon::start(dir.path());
        Self { dir, daemon }
    }

    fn runtime(&self) -> WorkerRuntime<FsStore> {
        let package = Package::decode(PACKAGE_BYTES).expect("echo package");
        let package_id = package.id();
        let bytes = package.encode();
        let store = FsStore::open(self.dir.path().join("packages")).expect("fs store");
        let (mut cache, _) = PackageCache::open(store).expect("cache");
        cache.install(&package_id, &bytes).expect("install package");
        let (instances, facts) = InstanceStore::load(self.dir.path()).expect("instance store");
        let (workspace, tree) = WorkspaceStore::load(self.dir.path()).expect("workspace store");
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let mut runtime =
            WorkerRuntime::new_workspace_store(cache, engine, workspace, tree).expect("runtime");
        runtime.register_schema(
            APP_ID,
            StateSchema {
                schema_version: SCHEMA_VERSION,
                registry: echo_registry,
            },
        );
        let mut runtime = runtime.with_instance_store(instances, facts);
        runtime.set_projects(BTreeSet::from([
            lattice_app_host::ProjectId::new(PROJECT).expect("project")
        ]));
        runtime.set_project_folders(std::collections::BTreeMap::from([(
            PROJECT.to_owned(),
            self.dir.path().to_string_lossy().into_owned(),
        )]));
        runtime
            .attach_proc_socket(self.daemon.socket.clone())
            .expect("attach proc daemon");
        runtime
    }

    fn world(&self) -> World<FsStore> {
        let package = Package::decode(PACKAGE_BYTES).expect("echo package");
        World::connect(self.runtime(), std::slice::from_ref(&package))
    }
}

/// `instance.create` tries before an app still unknown fails the test.
const CREATE_ATTEMPTS: usize = 500;

fn create_echo(world: &mut World<FsStore>) -> InstanceId {
    for _ in 0..CREATE_ATTEMPTS {
        match world.create_in(APP_ID, PROJECT) {
            InstanceCreateResponse::Ok(iid) => return InstanceId::new(&iid).expect("iid"),
            InstanceCreateResponse::Error(lattice_workspace::InstanceError::UnknownApp) => {}
            InstanceCreateResponse::Error(error) => panic!("create refused: {error:?}"),
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("case=echo-provisioned");
}

fn wait_until(
    world: &mut World<FsStore>,
    case: &str,
    mut done: impl FnMut(&World<FsStore>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if done(world) {
            return;
        }
        assert!(Instant::now() < deadline, "case={case} timed out");
        world.step();
        thread::sleep(Duration::from_millis(1));
    }
}

fn wait_running(world: &mut World<FsStore>, iid: &InstanceId) {
    wait_until(world, "echo-running", |world| {
        world.worker.phase(iid) == Some(InstancePhase::Running)
    });
}

/// Creates a session, tab, and placement of `iid` (same RPC flow as
/// `process_wiring::open_tab_with`).
fn attach_placement(world: &mut World<FsStore>, iid: &InstanceId) {
    let bytes = world
        .call(
            METHOD_SESSION_CREATE,
            lattice_workspace::encode_canonical(&SessionCreateRequest {
                project: PROJECT.to_owned(),
                title: "Echo".to_owned(),
            }),
        )
        .expect("session answer");
    let SessionCreateResponse::Ok(session) =
        lattice_workspace::decode_canonical(&bytes).expect("session decode")
    else {
        panic!("session refused");
    };
    let bytes = world
        .call(
            METHOD_TAB_CREATE,
            lattice_workspace::encode_canonical(&TabCreateRequest {
                session,
                title: "Main".to_owned(),
            }),
        )
        .expect("tab answer");
    let TabCreateResponse::Ok(tab) =
        lattice_workspace::decode_canonical(&bytes).expect("tab decode")
    else {
        panic!("tab refused");
    };
    let bytes = world
        .call(
            METHOD_PLACEMENT_ATTACH,
            lattice_workspace::encode_canonical(&PlacementAttachRequest {
                tab,
                instance: iid.as_str().to_owned(),
            }),
        )
        .expect("attach answer");
    match lattice_workspace::decode_canonical::<PlacementAttachResponse>(&bytes)
        .expect("attach decode")
    {
        PlacementAttachResponse::Ok(_) => {}
        PlacementAttachResponse::Error(error) => panic!("attach refused: {error:?}"),
    }
}

/// Waits until the deck attached the viewer and rendered the echo text node.
fn wait_viewer_ready(world: &mut World<FsStore>, iid: &InstanceId) {
    wait_until(world, "echo-viewer-ready", |world| {
        world.deck.is_attached(iid) && world.text(0, "echo.text").is_some()
    });
}

/// One latency sample split at the worker-commit boundary.
#[derive(Clone, Copy)]
struct Sample {
    /// Input queued → marker on screen.
    total: Duration,
    /// Input queued → marker in worker committed state.
    to_commit: Duration,
    /// Worker commit → marker rendered on deck.
    commit_to_render: Duration,
    /// `World::step` rounds until the marker rendered.
    steps: usize,
    /// Sum of `World::step` wall time: pump CPU of both owners.
    pump_cpu: Duration,
}

/// Worker committed `text` of the echo instance, when present.
fn worker_text(world: &World<FsStore>, iid: &InstanceId) -> Option<String> {
    let node = world
        .worker
        .runtime
        .host()
        .owner()
        .state(&lattice_workspace::instance_state_stream_name(iid))?;
    let lattice_sync_state::Node::Map(fields) = node else {
        return None;
    };
    match fields.get("text") {
        Some(lattice_sync_state::Node::String(text)) => Some(text.clone()),
        _ => None,
    }
}

/// Sends one `Submit` through the deck viewer path and steps until the
/// echoed marker reaches the rendered view tree.
fn measure_echo(world: &mut World<FsStore>, iid: &InstanceId, marker: &str) -> Sample {
    let input = ShellInput::Viewer(ViewerInput::new(
        iid.clone(),
        ShellSurface::Main,
        "echo.input",
        InputEvent::Submit {
            text: marker.to_owned(),
        },
    ));
    let outcome = world.deck.input(input).expect("viewer input routes");
    assert!(
        matches!(outcome, InputOutcome::Viewer { queued: 1, .. }),
        "case=input-accepted outcome={outcome:?}"
    );
    let start = Instant::now();
    let mut steps = 0_usize;
    let mut pump_cpu = Duration::ZERO;
    let mut to_commit = None;
    // The viewer renders only a bounded tail, so detect on the marker's end.
    let probe = &marker[marker.len().saturating_sub(1500)..];
    loop {
        let step_start = Instant::now();
        world.step();
        pump_cpu += step_start.elapsed();
        steps += 1;
        let now = start.elapsed();
        if to_commit.is_none()
            && worker_text(world, iid).is_some_and(|text| text.contains(probe))
        {
            to_commit = Some(now);
        }
        if world
            .text(0, "echo.text")
            .is_some_and(|text| text.contains(probe))
        {
            let to_commit = to_commit.unwrap_or(now);
            return Sample {
                total: now,
                to_commit,
                commit_to_render: now - to_commit,
                steps,
                pump_cpu,
            };
        }
        if now >= Duration::from_secs(30) {
            let phase = world.worker.phase(iid);
            let shown = world.text(0, "echo.text");
            panic!("case=echo-timeout marker={marker} phase={phase:?} shown={shown:?}");
        }
    }
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn report(name: &str, samples: &[Sample]) {
    let pick = |f: fn(&Sample) -> Duration| {
        let mut v: Vec<Duration> = samples.iter().map(f).collect();
        v.sort();
        (v[0], percentile(&v, 0.50), percentile(&v, 0.95), v[v.len() - 1])
    };
    let (tmin, t50, t95, tmax) = pick(|s| s.total);
    let (cmin, c50, c95, cmax) = pick(|s| s.to_commit);
    let (rmin, r50, r95, rmax) = pick(|s| s.commit_to_render);
    let cpu: Duration = samples.iter().map(|s| s.pump_cpu).sum();
    let steps: usize = samples.iter().map(|s| s.steps).sum();
    eprintln!(
        "{name}: n={} total min={tmin:?} p50={t50:?} p95={t95:?} max={tmax:?} | to_commit p50={c50:?} p95={c95:?} (min={cmin:?} max={cmax:?}) | commit→render p50={r50:?} p95={r95:?} (min={rmin:?} max={rmax:?}) | pump_cpu mean={:?} steps={steps}",
        samples.len(),
        cpu / samples.len() as u32,
    );
}

#[test]
fn echo_round_trip_latency() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_echo(&mut world);
    wait_running(&mut world, &iid);
    attach_placement(&mut world, &iid);
    wait_viewer_ready(&mut world, &iid);

    // Warmup: first echo pays package/instance/JIT one-time costs.
    let warm = measure_echo(&mut world, &iid, "warmup-marker");
    eprintln!("warmup: {:?}", warm.total);

    // Single-marker round trips: the keystroke-level latency sample.
    let mut singles = Vec::new();
    for i in 0..200 {
        let marker = format!("m{i:04}-single");
        singles.push(measure_echo(&mut world, &iid, &marker));
    }
    report("single-submit", &singles);

    // Larger payloads: same path, more bytes through PTY and state.
    for (name, len) in [("1KiB", 1024_usize), ("4KiB", 4096), ("16KiB", 16384)] {
        let mut samples = Vec::new();
        for i in 0..20 {
            let mut marker = format!("bulk-{name}-{i:02}-");
            marker.push_str(&"x".repeat(len - marker.len() - 8));
            marker.push_str(&format!("-{i:02}"));
            samples.push(measure_echo(&mut world, &iid, &marker));
        }
        report(name, &samples);
    }

    // Burst: 50 submits queued back-to-back; per-marker latency still
    // measured from its own submit to its echo on screen.
    let mut burst = Vec::new();
    for i in 0..50 {
        let marker = format!("burst-{i:03}");
        burst.push(measure_echo(&mut world, &iid, &marker));
    }
    report("burst-sequential", &burst);
}
