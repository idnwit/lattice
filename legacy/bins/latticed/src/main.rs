#![doc = include_str!("../README.md")]
// Binaries may print (.rules/engineering.md, Lints).
#![allow(clippy::print_stdout)]

mod config;
mod control;
mod files;
mod logs;
mod packages;
mod pair;
mod relay;
mod runtime;
mod trust;

use runtime::runtime_dir;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;
use clap::Parser;
use lattice_control::{Key, Layers, RELAY_ENV, Request};
use lattice_files::{DirLock, LockError};
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_quic::QuicTransport;
use lattice_transport::Transport as _;
use lattice_worker::{BootEpoch, DecksFile, PeerPolicy, ProcClient, WorkerHost};

use files::WorkerFiles;
use tokio::sync::watch;

/// Overrides the data dir (specs/core/01-connectivity.md, Files).
const DATA_DIR_ENV: &str = "LATTICE_DATA_DIR";

/// `--version`: the build version (D62).
fn version() -> String {
    build_version(env!("CARGO_PKG_VERSION"), option_env!("LATTICE_BUILD_SHA"))
}

/// `X.Y.Z+<sha>` when CI set `LATTICE_BUILD_SHA` (12 hex digits of the commit), else `X.Y.Z`.
fn build_version(pkg: &str, sha: Option<&str>) -> String {
    match sha {
        Some(sha) => format!("{pkg}+{sha}"),
        None => pkg.to_owned(),
    }
}

/// Command-line arguments.
#[derive(Debug, Parser)]
#[command(version = version(), about)]
struct Args {
    /// UDP address to listen on (`listen.addr`; default `0.0.0.0:7441`).
    #[arg(long)]
    listen: Option<String>,
    /// Home relay URL `udp://host:port` or `none` (`relay.addr`; beats
    /// `$LATTICE_RELAY` and the config file).
    #[arg(long)]
    relay: Option<String>,
    /// `latticed-proc` socket. Default: `$LATTICE_PROC_SOCK`, else the runtime dir.
    #[arg(long)]
    proc_sock: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let data = data_dir()?;
    init_logs(&data)?;
    let args = Args::parse();
    let worker = data.join("worker");
    let layers = layers(args.relay.as_deref(), args.listen.as_deref())?;
    let proc_sock = args
        .proc_sock
        .unwrap_or_else(|| ProcClient::default_path(runtime::uid()));
    // The runtime dir holds `proc.sock`: refused unless private (specs/core/01-connectivity.md, Files).
    runtime_dir()?;
    serve(&worker, layers, &proc_sock).await
}

/// Stderr as before (`RUST_LOG`), plus `<data dir>/logs/worker.log` at `logs::FILE_LEVEL` (specs/features/logs.md).
fn init_logs(data: &Path) -> anyhow::Result<()> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::{EnvFilter, Layer, filter::filter_fn, fmt};

    let dir = private_dir(&data.join("logs"))?;
    let file = logs::LogDir::new(&dir, logs::SOURCE, logs::MAX_BYTES);
    let stderr = fmt::layer().with_filter(EnvFilter::from_default_env());
    let to_file = fmt::layer()
        .event_format(logs::LineFormat)
        .with_ansi(false)
        .with_writer(file)
        .with_filter(filter_fn(|meta| {
            logs::passes(logs::Level::from_tracing(meta.level()), logs::FILE_LEVEL)
        }));
    tracing_subscriber::registry()
        .with(stderr)
        .with(to_file)
        .init();
    Ok(())
}

/// The flag and environment layers of the worker config (specs/features/settings.md, rule 33).
fn layers(relay: Option<&str>, listen: Option<&str>) -> anyhow::Result<Layers> {
    let mut layers = Layers::new(host_name());
    if let Some(value) = std::env::var_os(RELAY_ENV) {
        let value = value
            .to_str()
            .with_context(|| format!("config.invalid_value: ${RELAY_ENV} is not UTF-8"))?;
        layers = layers
            .env(Key::RelayAddr, value)
            .map_err(|e| anyhow::anyhow!("{e} (${RELAY_ENV})"))?;
    }
    for (key, flag, value) in [
        (Key::RelayAddr, "--relay", relay),
        (Key::ListenAddr, "--listen", listen),
    ] {
        if let Some(value) = value {
            layers = layers
                .flag(key, value)
                .map_err(|e| anyhow::anyhow!("{e} ({flag})"))?;
        }
    }
    Ok(layers)
}

/// Runs the worker daemon until the transport closes. `worker` is `<data dir>/worker`.
async fn serve(worker: &Path, layers: Layers, proc_sock: &Path) -> anyhow::Result<()> {
    // Versions of this boot start here, above every version of an earlier boot
    // (06-apps.md, Sync to viewers rules 10–12).
    let epoch = BootEpoch::from_unix_millis(unix_millis());
    // Start order (04-worker.md, `latticed`; specs/core/00-system-model.md, rule 1).
    // 1. Lock: one latticed per data dir, held until the process ends.
    let lock = DirLock::acquire(worker, runtime::uid()).map_err(lock_error)?;
    files::remove_leftovers(&lock, worker);
    // An invalid config file fails the start (specs/features/settings.md, rule 36).
    let store = config::ConfigStore::load(config::config_path(worker), layers, lock)?;
    let decks = worker.join("decks");
    let (files, owner_ended) = WorkerFiles::start(store, DecksFile::new(decks.clone()))
        .context("start the worker files owner")?;
    // 2. Key.
    let key = load_or_create_key(&worker.join("node.key"))?;
    // 3. Control socket: served from now on; config requests need nothing below, and
    // `Pair` waits for the transport (step 5).
    let listener = control::bind(&worker.join(lattice_control::SOCKET_FILE))?;
    let (pairing, slot) = watch::channel(None);
    tokio::spawn(control::serve(
        listener,
        runtime::uid(),
        Arc::new(handler(files.clone(), slot)),
    ));
    tokio::spawn(files::watch_config(files.clone()));
    // 4. latticed-proc.
    let proc = ProcClient::connect(proc_sock).await.with_context(|| {
        format!(
            "no latticed-proc at {}: start it first",
            proc_sock.display()
        )
    })?;
    // 5. The link and QUIC, at the configured home relay or direct.
    let resolved = files.current();
    let config = relay::link_config(key, &resolved).await?;
    let (parts, link) = lattice_link::bind(config).await?;
    let transport = Arc::new(QuicTransport::start(parts)?);
    tokio::spawn(relay::follow(files.clone(), link.clone(), resolved));
    let addr = link.local_addr();
    // Follows edits of the allowlist file; revoked decks' connections close (rule 13).
    let (policy, follower) = PeerPolicy::allow_file(decks);
    tokio::spawn(follower.follow());
    // The link trusts the paired decks (15-link.md › Handle).
    if let Some(paired) = policy.paired() {
        tokio::spawn(trust::follow(link.clone(), paired));
    }
    let open = serve_pairing(&files, link, transport.local_id(), &pairing);
    let engine = lattice_wasm::engine().map_err(|e| anyhow::anyhow!(e.code()))?;
    // 6. Install the cached packages.
    let cache = private_dir(&worker.join("packages"))?;
    let loader = packages::package_loader(engine, cache.clone());
    let apps = packages::cached_packages(&cache, &loader, epoch);
    let host = WorkerHost::new(transport, proc, policy, apps, loader).with_pairing(open);
    // 7. Serve.
    tracing::info!(%addr, "worker listening; allowlisted decks only");
    run_host(host, owner_ended).await
}

/// Pairing is served from now on (specs/core/01-connectivity.md, rules 1–4; D66): a deck that pairs is
/// saved to `worker/decks`, and the host serves its connection. Publishes the control
/// socket's side to `slot` and returns the host's.
fn serve_pairing(
    files: &WorkerFiles,
    link: lattice_link::LinkHandle,
    worker: lattice_key::NodeId,
    slot: &watch::Sender<Option<Arc<pair::Pairing>>>,
) -> lattice_worker::Pairing {
    let save_files = files.clone();
    let save: lattice_worker::SaveFn = Arc::new(move |deck, name| {
        let files = save_files.clone();
        Box::pin(async move { files.add_deck(deck, name).await })
    });
    let open = lattice_worker::Pairing::spawn(save);
    let ready = pair::Pairing::new(worker, link, files.clone(), open.clone());
    slot.send_replace(Some(Arc::new(ready)));
    open
}

/// Serves until the transport closes, or fails once the worker-files owner ended: a dead
/// owner fails every config request for good, so `latticed` exits and the service manager
/// restarts it (specs/features/settings.md, rule 34).
async fn run_host(
    host: WorkerHost<Arc<QuicTransport>>,
    owner_ended: files::OwnerEnded,
) -> anyhow::Result<()> {
    tokio::select! {
        served = host.run() => Ok(served?),
        () = owner_ended.wait() => {
            tracing::error!(code = "worker.files_ended", "worker files owner ended; exiting");
            anyhow::bail!("worker.files_ended: the worker files owner ended; restart latticed")
        }
    }
}

/// The control socket's handler: `Pair` opens a pairing, config requests go to the worker-files
/// owner.
fn handler(
    files: WorkerFiles,
    slot: pair::PairingSlot,
) -> impl Fn(Request) -> control::ReplyFuture + Send + Sync + 'static {
    move |req| match req {
        Request::Pair { name } => {
            let slot = slot.clone();
            Box::pin(async move { Some(pair::pair(slot, name).await) })
        }
        req => {
            let files = files.clone();
            Box::pin(async move {
                let reply = files.control(req).await;
                if reply.is_none() {
                    // No reply: the CLI reports `worker.busy`.
                    tracing::error!("worker files owner ended; config request unanswered");
                }
                reply
            })
        }
    }
}

/// `worker.already_running` when another process holds the `worker/` lock (rule 1).
fn lock_error(e: LockError) -> anyhow::Error {
    match e {
        LockError::Locked => {
            anyhow::anyhow!("worker.already_running: another latticed holds this data dir")
        }
        other => anyhow::Error::new(other),
    }
}

/// The host name (`hostname -s`), else `worker`.
fn host_name() -> String {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "worker".to_owned())
}

/// Milliseconds since the Unix epoch: the boot epoch of this run.
fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// The data dir (specs/core/01-connectivity.md, Files): `$LATTICE_DATA_DIR`, else the OS data dir.
/// `lattice-deck-core` callers resolve the same dir.
fn data_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("no HOME")?;
    if cfg!(target_os = "macos") {
        return Ok(home.join("Library/Application Support/lattice"));
    }
    Ok(match std::env::var_os("XDG_DATA_HOME") {
        Some(xdg) => PathBuf::from(xdg).join("lattice"),
        None => home.join(".local/share/lattice"),
    })
}

/// Creates `dir` (mode 0700) if missing.
pub(crate) fn private_dir(dir: &Path) -> anyhow::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("create {}", dir.display()))?;
    Ok(dir.to_owned())
}

/// Reads the node key, or creates it with mode 0600 when the file is missing. A file that
/// is not exactly 32 bytes fails with `worker.bad_key` and is never overwritten
/// (specs/core/00-system-model.md, rule 1 step 2). Never logs the bytes.
fn load_or_create_key(path: &Path) -> anyhow::Result<NodeKey> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut bytes = [0u8; 32];
    match std::fs::read(path) {
        Ok(found) => {
            bytes = <[u8; 32]>::try_from(found.as_slice()).map_err(|_| {
                anyhow::anyhow!(
                    "worker.bad_key: {} is not 32 bytes; restore it, or delete it to make a new identity (then pair again)",
                    path.display()
                )
            })?;
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("read {}", path.display()));
        }
        Err(_) => {
            std::fs::File::open("/dev/urandom")
                .and_then(|mut r| r.read_exact(&mut bytes))
                .context("read /dev/urandom")?;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
                .context("create node key")?;
            std::io::Write::write_all(&mut f, &bytes).context("write node key")?;
        }
    }
    Ok(NodeKey::from_secret(SecretKeyBytes::new(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04-worker.md, `latticed` start order.
    #[tokio::test]
    async fn a_missing_proc_daemon_is_named() {
        let dir = std::env::temp_dir().join(format!("latticed-noproc-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let files = private_dir(&dir.join("worker")).unwrap();
        let sock = dir.join("missing.sock");
        let layers = Layers::new("h".into())
            .flag(Key::ListenAddr, "127.0.0.1:0")
            .unwrap();
        let err = serve(&files, layers, &sock).await.unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains(&sock.display().to_string()), "msg={msg}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// specs/core/00-system-model.md, Invariant 5.
    #[tokio::test]
    async fn a_second_latticed_exits_already_running() {
        let dir = std::env::temp_dir().join(format!("latticed-twice-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let files = private_dir(&dir.join("worker")).unwrap();
        let _first = DirLock::acquire(&files, runtime::uid()).unwrap();
        let layers = Layers::new("h".into());
        let err = serve(&files, layers, &dir.join("p.sock"))
            .await
            .unwrap_err();
        assert!(
            format!("{err}").starts_with("worker.already_running"),
            "err={err}"
        );
        assert!(!files.join("node.key").exists(), "nothing past step 1");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// specs/core/00-system-model.md, Invariant 5: the lock, not timing, picks one daemon.
    #[test]
    fn two_concurrent_latticed_starts_leave_one_running() {
        let dir = std::env::temp_dir().join(format!("latticed-race-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let files = dir.join("worker");
        let results: Vec<Result<DirLock, LockError>> = std::thread::scope(|s| {
            let starts: Vec<_> = (0..2)
                .map(|_| s.spawn(|| DirLock::acquire(&files, runtime::uid())))
                .collect();
            starts.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let running = results.iter().filter(|r| r.is_ok()).count();
        let refused = results
            .into_iter()
            .filter_map(Result::err)
            .map(|e| format!("{}", lock_error(e)))
            .collect::<Vec<_>>();
        assert_eq!(running, 1);
        assert!(
            refused[0].starts_with("worker.already_running"),
            "{refused:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_node_key_of_another_size_is_bad_and_kept() {
        let dir = std::env::temp_dir().join(format!("latticed-badkey-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let files = private_dir(&dir).unwrap();
        let path = files.join("node.key");
        for len in [0usize, 31, 33] {
            std::fs::write(&path, vec![1u8; len]).unwrap();
            let err = load_or_create_key(&path).unwrap_err();
            assert!(format!("{err}").starts_with("worker.bad_key"), "len={len}");
            assert_eq!(
                std::fs::read(&path).unwrap().len(),
                len,
                "never overwritten"
            );
        }
        std::fs::remove_file(&path).unwrap();
        let made = load_or_create_key(&path).unwrap();
        let again = load_or_create_key(&path).unwrap();
        assert_eq!(
            made.node_id(),
            again.node_id(),
            "a missing key is made once"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_ci_build_appends_the_commit_to_its_version() {
        let cases = [
            ("ci", Some("0123456789ab"), "0.1.0+0123456789ab"),
            ("local", None, "0.1.0"),
        ];
        for (name, sha, want) in cases {
            assert_eq!(build_version("0.1.0", sha), want, "case={name}");
        }
    }

    #[test]
    fn version_prints_the_build_version() {
        use clap::CommandFactory;
        let pkg = env!("CARGO_PKG_VERSION");
        let want = match option_env!("LATTICE_BUILD_SHA") {
            Some(sha) => [pkg, sha].join("+"),
            None => pkg.to_owned(),
        };
        assert_eq!(
            Args::command().render_version(),
            format!("latticed {want}\n")
        );
    }
}
