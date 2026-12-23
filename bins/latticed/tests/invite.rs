//! `lattice pair` against a real `latticed`, over loopback and through a real
//! `lattice-relay`, with a deck-role node that pastes the printed payload
//! (`docs/specs/core/07-pairing-invite.md`). The `lattice` and `lattice-relay`
//! programs are the ones the workspace build put beside `latticed`.
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

mod common;

use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{DEADLINE, Daemon, fake_proc, free_port, identity, loopback};
use lattice_link_contract::{Chain, NodeId};
use lattice_node::{DataDirLock, NodeHandle, NodeOptions, NodeRuntime, PairingHandle, PinState};
use lattice_pairing::{CONFIG_FILE, Config, Role, load_config, parse_payload, save_config};
use lattice_workspace::{
    InstanceCreateRequest, InstanceCreateResponse, METHOD_INSTANCE_CREATE, decode_canonical,
    encode_canonical,
};

/// A program the workspace build put beside `latticed`.
fn program(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_latticed")).with_file_name(name);
    assert!(path.exists(), "case=build the workspace first: {path:?}");
    path
}

/// A child process that is killed when the test ends.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        // Err: it already exited.
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// A running `lattice pair` whose payload line was read.
struct PairCommand {
    child: Guard,
    stdout: BufReader<ChildStdout>,
    payload: String,
}

fn lattice_pair(data_dir: &Path) -> Command {
    let mut command = Command::new(program("lattice"));
    command.arg("--data-dir").arg(data_dir).arg("pair");
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

impl PairCommand {
    fn start(data_dir: &Path) -> Self {
        let mut child = Guard(lattice_pair(data_dir).spawn().expect("lattice pair"));
        let mut stdout = BufReader::new(child.0.stdout.take().expect("stdout"));
        let mut payload = String::new();
        stdout.read_line(&mut payload).expect("payload line");
        assert!(payload.contains("\"secret\":\""), "case=payload {payload}");
        Self {
            child,
            stdout,
            payload,
        }
    }

    /// Waits for the exit; returns success, the rest of stdout, and stderr.
    fn finish(mut self) -> (bool, String, String) {
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.0.try_wait().expect("try_wait") {
                break status;
            }
            assert!(started.elapsed() < DEADLINE, "case=lattice pair exits");
            thread::sleep(Duration::from_millis(20));
        };
        let (mut stdout, mut stderr) = (String::new(), String::new());
        self.stdout.read_to_string(&mut stdout).expect("stdout");
        let mut err = self.child.0.stderr.take().expect("stderr");
        err.read_to_string(&mut stderr).expect("stderr");
        (status.success(), stdout, stderr)
    }
}

struct Deck {
    dir: tempfile::TempDir,
    node: NodeHandle,
    pairing: PairingHandle,
}

impl Deck {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("deck dir");
        let name = Some("test deck".to_owned());
        let config = Config::new(Role::Deck, Vec::new(), name).expect("config");
        save_config(dir.path(), &config).expect("save");
        let lock = DataDirLock::acquire(dir.path()).expect("lock");
        let options = NodeOptions::configured(dir.path().into(), loopback(0));
        let mut node = NodeRuntime::start(&options).expect("deck node");
        let pairing = node.start_pairing(dir.path(), lock).expect("pairing");
        Self { dir, node, pairing }
    }

    fn paste(&self, payload: &str) -> NodeId {
        let local = self.node.local_id();
        let pin = parse_payload(payload, local, Role::Deck).expect("payload");
        let peer = pin.peer_id();
        self.pairing.add(pin).expect("add");
        peer
    }

    fn wait_paired(&self, worker: NodeId) {
        let started = Instant::now();
        while self.pairing.states().borrow().get(&worker) != Some(&PinState::Paired) {
            assert!(started.elapsed() < DEADLINE, "case=deck paired");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// One call the worker runtime answers.
    fn call(&self, worker: NodeId) {
        let conn = self.node.connect_with_timeout(worker, DEADLINE);
        let rpc = conn.expect("connect").rpc();
        let request = InstanceCreateRequest {
            app: "nobody".to_owned(),
            project: "0123456789abcdef0123456789abcdef".to_owned(),
        };
        let executor = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("executor");
        let answer = executor.block_on(async {
            let bytes = encode_canonical(&request);
            let call = rpc.unary_call_bytes(METHOD_INSTANCE_CREATE, &bytes);
            tokio::time::timeout(DEADLINE, call).await
        });
        let bytes = answer.expect("in time").expect("answered");
        decode_canonical::<InstanceCreateResponse>(&bytes).expect("canonical");
    }
}

/// A worker data dir advertising `chain`, registering at `relay`.
fn worker_dir(chain: Chain, relay: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("worker dir");
    let mut config = Config::new(Role::Worker, vec![chain], None).expect("config");
    config.set_relay(relay).expect("relay");
    save_config(dir.path(), &config).expect("save");
    dir
}

fn config_text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(CONFIG_FILE)).expect("config")
}

/// The whole flow with no restart anywhere.
fn pairs_and_calls(worker: &Path, port: u16) {
    let _proc = fake_proc(worker);
    let daemon = Daemon::start(worker, port);
    let mut deck = Deck::start();
    let worker_id = identity(worker);
    let command = PairCommand::start(worker);
    assert!(!config_text(worker).contains("[[peers]]"), "case=not_yet");
    assert!(!config_text(deck.dir.path()).contains("[[peers]]"));
    let secret = command.payload.split("\"secret\":\"").nth(1);
    let secret = secret.and_then(|rest| rest.get(..32)).expect("secret");
    let secret = secret.to_owned();

    assert_eq!(deck.paste(&command.payload), worker_id);
    let (success, stdout, stderr) = command.finish();
    assert!(success, "case=exit_zero {stderr}");
    assert_eq!(stdout, "", "case=payload_only_on_stdout");
    let short = deck.node.local_id().to_hex();
    let paired = format!("paired with test deck ({})", &short[..8]);
    assert!(
        stderr.contains("Paste this into Add worker"),
        "case={stderr}"
    );
    assert!(stderr.contains(&paired), "case={stderr}");
    deck.wait_paired(worker_id);

    let saved = load_config(worker).expect("worker config");
    let pinned = saved.peers().first().expect("deck pinned");
    assert_eq!(pinned.peer_id(), deck.node.local_id());
    assert_eq!(pinned.name(), Some("test deck"), "case=name");
    let saved = load_config(deck.dir.path()).expect("deck config");
    assert_eq!(saved.peers().len(), 1, "case=worker_pinned");
    for dir in [worker, deck.dir.path()] {
        assert!(!config_text(dir).contains(&secret), "case=secret_not_saved");
    }
    deck.call(worker_id);
    let log = daemon.log();
    assert!(!log.contains(&secret), "case=secret_not_logged");
    let (status, _, stderr) = daemon.stop("TERM");
    assert!(status.success(), "case=stop {stderr}");
    deck.node.shutdown().expect("shutdown");
}

#[test]
fn lattice_pair_and_a_paste_pair_over_loopback() {
    let port = free_port();
    let worker = worker_dir(Chain::direct(loopback(port)), None);
    pairs_and_calls(worker.path(), port);
}

#[test]
fn lattice_pair_and_a_paste_pair_through_a_real_relay() {
    let listen = loopback(free_port());
    let relay = Command::new(program("lattice-relay"))
        .args(["--listen", &listen.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("lattice-relay");
    let _relay = Guard(relay);
    let address = format!("udp://{listen}");
    let worker = worker_dir(Chain::relayed(listen), Some(&address));
    pairs_and_calls(worker.path(), free_port());
}

#[test]
fn leaving_lattice_pair_closes_the_invite() {
    let port = free_port();
    let worker = worker_dir(Chain::direct(loopback(port)), None);
    let _proc = fake_proc(worker.path());
    let daemon = Daemon::start(worker.path(), port);
    let command = PairCommand::start(worker.path());
    let payload = command.payload.clone();
    drop(command);
    // The node sees the client leave within its poll.
    thread::sleep(Duration::from_millis(500));
    let deck = Deck::start();
    let peer = deck.paste(&payload);
    thread::sleep(Duration::from_millis(1_500));
    let pending = deck.pairing.states().borrow().get(&peer).copied();
    assert!(
        matches!(pending, Some(PinState::Pending { .. })),
        "case=never_paired {pending:?}"
    );
    assert!(!config_text(worker.path()).contains("[[peers]]"));
    drop(daemon);
}

#[test]
fn lattice_pair_without_a_running_worker_fails() {
    let worker = worker_dir(Chain::direct(loopback(free_port())), None);
    let deck = tempfile::tempdir().expect("deck dir");
    let config = Config::new(Role::Deck, Vec::new(), None).expect("config");
    save_config(deck.path(), &config).expect("save");
    for (case, dir) in [("stopped", worker.path()), ("deck", deck.path())] {
        let output = lattice_pair(dir).output().expect("lattice pair");
        assert!(!output.status.success(), "case={case}_nonzero");
        assert!(output.stdout.is_empty(), "case={case}_stdout");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with("node.not_running: "),
            "case={case} {stderr}"
        );
    }
}
