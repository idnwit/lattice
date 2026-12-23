//! The startup steps of LD-23, in order, then serving and shutdown.

use crate::args::RunArgs;
use crate::error::DaemonError;
use crate::serve;
use crate::signals::StopSignals;
use lattice_app_runtime::{
    InstanceStore, ProjectStore, RuntimeError, StateSchema, WorkerRuntime, WorkspaceStore,
};
use lattice_log::{LOG_DIR_NAME, LogGuard, Stderr};
use lattice_node::{DataDirLock, NodeOptions, NodeRuntime};
use lattice_package_cache::{FsStore, PackageCache};
use lattice_pairing::{Config, Role, load_config};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Log file component name: the binary's name (LG-1).
const LOG_COMPONENT: &str = "latticed";

/// The package cache entry of the data dir (LD-22).
const PACKAGE_DIR: &str = "packages";

/// The worker runtime over the durable package cache.
pub(crate) type Runtime = WorkerRuntime<FsStore>;

/// Runs the startup steps, serves until a stop signal (`Ok`) or a fatal
/// failure (`Err`), and flushes the log before returning (LD-18).
pub(crate) fn run(args: &RunArgs) -> Result<(), DaemonError> {
    let data_dir = resolve_data_dir(args)?;
    let config = load_config(&data_dir).map_err(|error| DaemonError::pairing(&error))?;
    if config.role() != Role::Worker {
        return Err(DaemonError::role());
    }
    let guard = init_log(&data_dir)?;
    let result = lock_and_serve(&data_dir, config, args.bind);
    match &result {
        Ok(()) => tracing::info!("latticed stopped"),
        Err(error) => tracing::error!(
            code = error.code(),
            detail = error.message(),
            "latticed failed"
        ),
    }
    drop(guard);
    result
}

/// LD-1, PAIR-15: `--data-dir`, then the environment.
fn resolve_data_dir(args: &RunArgs) -> Result<PathBuf, DaemonError> {
    args.data_dir
        .clone()
        .or_else(lattice_pairing::data_dir)
        .ok_or_else(|| DaemonError::usage("no data dir: pass --data-dir or set LATTICE_DATA_DIR"))
}

/// Step 2: a log directory or file unusable at start is `latticed.io`
/// (LD-20, LG-3).
fn init_log(data_dir: &Path) -> Result<LogGuard, DaemonError> {
    lattice_log::init(&data_dir.join(LOG_DIR_NAME), LOG_COMPONENT, Stderr::Off)
        .map_err(|error| DaemonError::io(format!("{}: {error}", error.code())))
}

/// PAIR-75: the data dir is this process's alone before anything in it is
/// opened.
fn lock_and_serve(data_dir: &Path, config: Config, bind: SocketAddr) -> Result<(), DaemonError> {
    let lock = DataDirLock::acquire(data_dir).map_err(|error| DaemonError::control(&error))?;
    start_and_serve(data_dir, config, bind, lock)
}

/// Steps 3 to 5, then shutdown: connections close before the node stops.
/// The node starts from step 1's `config` snapshot (LD-5).
fn start_and_serve(
    data_dir: &Path,
    config: Config,
    bind: SocketAddr,
    lock: DataDirLock,
) -> Result<(), DaemonError> {
    let relay = config.relay().is_some();
    let mut runtime = open_runtime(data_dir, &config)?;
    runtime
        .attach_proc_daemon(data_dir)
        .map_err(|error| match error {
            RuntimeError::Proc(message) => DaemonError::proc(message),
            other => runtime_error(other),
        })?;
    let executor = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| DaemonError::io(format!("runtime: {error}")))?;
    let stop = {
        let _context = executor.enter();
        StopSignals::install()?
    };
    let options = NodeOptions::configured(data_dir.to_path_buf(), bind);
    let mut node = NodeRuntime::start_with_config(&options, config).map_err(DaemonError::node)?;
    // PAIR-69: the control socket.
    node.start_pairing(data_dir, lock)
        .map_err(|error| DaemonError::control(&error))?;
    tracing::info!(
        peer = %node.local_id(),
        bind = %bind,
        relay,
        "latticed started"
    );
    let served = serve::serve(&executor, &mut node, runtime, stop);
    // Dropping the executor drops every connection task first.
    drop(executor);
    let closed = node
        .shutdown()
        .map_err(|error| DaemonError::io(format!("node shutdown: {error}")));
    served.and(closed)
}

/// Step 3: the durable stores load and the worker project roots resolve
/// before any connection (LD-15, FSR-3).
fn open_runtime(data_dir: &Path, config: &Config) -> Result<Runtime, DaemonError> {
    let store_error =
        |code: &str, error: &dyn std::fmt::Display| DaemonError::store(format!("{code}: {error}"));
    let projects =
        ProjectStore::load(data_dir).map_err(|error| store_error(error.code(), &error))?;
    let (workspace_store, workspace_tree) =
        WorkspaceStore::load(data_dir).map_err(|error| store_error(error.code(), &error))?;
    let (instance_store, instance_facts) =
        InstanceStore::load(data_dir).map_err(|error| store_error(error.code(), &error))?;
    let roots = crate::folders::resolve_roots(config, data_dir)?;
    let packages = FsStore::open(data_dir.join(PACKAGE_DIR))
        .map_err(|error| store_error(error.code(), &error))?;
    let (cache, discarded) =
        PackageCache::open(packages).map_err(|error| store_error(error.code(), &error))?;
    for entry in &discarded {
        tracing::warn!(reason = ?entry.reason(), "package cache entry discarded");
    }
    let engine = WasmEngine::new(EngineLimits::default())
        .map_err(|error| DaemonError::io(format!("wasm engine: {error}")))?;
    let mut runtime =
        WorkerRuntime::new_workspace_store(cache, engine, workspace_store, workspace_tree)
            .map_err(runtime_error)?
            .with_instance_store(instance_store, instance_facts);
    // DEMO-20: the built-in demo app's state schema.
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: lattice_demo_package::demo_registry,
        },
    );
    // R9: the built-in terminal app's state schema.
    runtime.register_schema(
        lattice_terminal_package::APP_ID,
        StateSchema {
            schema_version: lattice_terminal_package::SCHEMA_VERSION,
            registry: lattice_terminal_package::terminal_registry,
        },
    );
    // R8: the built-in files manager app's state schema.
    runtime.register_schema(
        lattice_files_package::APP_ID,
        StateSchema {
            schema_version: lattice_files_package::SCHEMA_VERSION,
            registry: lattice_files_package::files_registry,
        },
    );
    // R9/1.4: the built-in worker stats app's state schema.
    runtime.register_schema(
        lattice_stats_package::APP_ID,
        StateSchema {
            schema_version: lattice_stats_package::SCHEMA_VERSION,
            registry: lattice_stats_package::stats_registry,
        },
    );
    runtime
        .with_projects(projects, crate::folders::probe(), roots)
        .map_err(runtime_error)
}

/// Runtime construction failures backed by a corrupt durable workspace
/// store keep the store class; host and entropy failures are fatal I/O.
fn runtime_error(error: RuntimeError) -> DaemonError {
    let message = format!("{}: {error}", error.code());
    match error {
        RuntimeError::WorkspaceTree => DaemonError::store(message),
        RuntimeError::Proc(_) => DaemonError::proc(message),
        _ => DaemonError::io(message),
    }
}
