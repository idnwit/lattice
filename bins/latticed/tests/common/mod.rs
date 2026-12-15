//! Shared harness: data dirs written with the pairing config writers and a
//! spawned `latticed` process.
#![allow(
    dead_code,
    reason = "each integration test binary uses a different subset"
)]

use std::io::Read as _;
use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use lattice_link_contract::{Chain, NodeId, PeerAddr};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use lattice_proc_ipc::{ErrorCode, Reply, Request, decode_request, encode_reply};
use lattice_proc_wire::FrameDecoder;

/// Hang backstop for one process or network step, not a latency bound.
pub(crate) const DEADLINE: Duration = Duration::from_secs(20);

/// The log message of a completed start.
const STARTED: &str = "latticed started";

/// The project id the seeded store holds.
pub(crate) const STORED: &str = "0123456789abcdef0123456789abcdef";

pub(crate) fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

pub(crate) fn free_port() -> u16 {
    UdpSocket::bind(loopback(0))
        .expect("reserve udp port")
        .local_addr()
        .expect("local addr")
        .port()
}

/// The identity of the node whose data dir is `dir`, created on first use.
pub(crate) fn identity(dir: &Path) -> NodeId {
    load_or_create_identity(dir).expect("identity").node_id()
}

/// A worker data dir advertising `port` and pinning `decks`.
pub(crate) fn worker_config(dir: &Path, port: u16, decks: &[NodeId]) {
    let mut config =
        Config::new(Role::Worker, vec![Chain::direct(loopback(port))], None).expect("config");
    for deck in decks {
        let pin = PeerPin::new(*deck, None, Vec::new()).expect("deck pin");
        config.upsert_peer(pin).expect("pin usable");
    }
    save_config(dir, &config).expect("write worker config");
}

/// A deck data dir pinning `worker` at its loopback `port`.
pub(crate) fn deck_config(dir: &Path, worker: NodeId, port: u16) {
    let mut config = Config::new(Role::Deck, Vec::new(), None).expect("config");
    let address = PeerAddr::new(worker, Chain::direct(loopback(port)));
    let pin = PeerPin::new(worker, None, vec![address]).expect("worker pin");
    config.upsert_peer(pin).expect("pin usable");
    save_config(dir, &config).expect("write deck config");
}

/// Writes a project store holding [`STORED`] at `folder`.
pub(crate) fn seed_projects(dir: &Path, folder: &Path) {
    let text = format!(
        "[[projects]]\nid = \"{STORED}\"\nname = \"work\"\nfolder = \"{}\"\ncreated = 1\n",
        folder.display()
    );
    std::fs::write(dir.join(lattice_app_runtime::PRJ_STORE_FILE), text).expect("seed store");
}

pub(crate) fn latticed() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_latticed"));
    command.env_remove("LATTICE_DATA_DIR");
    command.env_remove("XDG_RUNTIME_DIR");
    command
}

/// One fake `latticed-proc` listener on `<dir>/run/proc.sock` answering the
/// startup `Hello` and `List` requests of `latticed` (LD-28).
pub(crate) struct FakeProc {
    _path: PathBuf,
}

pub(crate) fn fake_proc(dir: &Path) -> FakeProc {
    let runtime = dir.join("run");
    std::fs::create_dir_all(&runtime).expect("runtime dir");
    let path = runtime.join("proc.sock");
    let listener = UnixListener::bind(&path).expect("bind fake proc socket");
    thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            thread::spawn(move || serve_fake_proc(stream));
        }
    });
    FakeProc { _path: path }
}

fn serve_fake_proc(mut stream: UnixStream) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut decoder = FrameDecoder::new();
    let mut buf = [0_u8; 4096];
    loop {
        loop {
            match decoder.next_frame() {
                Ok(Some(frame)) => {
                    let reply = match decode_request(&frame) {
                        Ok(Some(Request::Hello { .. })) => Reply::Hello {
                            version: 1,
                            features: 0,
                        },
                        Ok(Some(Request::List)) => Reply::Journals(Vec::new()),
                        _ => Reply::Error {
                            code: ErrorCode::Unsupported,
                            msg: "proc.unsupported".to_owned(),
                        },
                    };
                    let mut wire = Vec::new();
                    encode_reply(&reply, &mut wire).expect("encode fake reply");
                    if stream.write_all(&wire).is_err() {
                        return;
                    }
                }
                Ok(None) => break,
                Err(_) => return,
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => decoder.push(&buf[..n]),
        }
    }
}

/// Runs `latticed` with `args` to completion.
pub(crate) fn run(args: &[&str]) -> Output {
    latticed()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run latticed")
}

/// The exit line's code: stderr must be exactly one `<code>: <message>` line.
pub(crate) fn exit_code(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "case=nonzero stderr={stderr}");
    assert!(output.stdout.is_empty(), "case=stdout_empty");
    assert_eq!(stderr.lines().count(), 1, "case=one_line stderr={stderr}");
    assert!(stderr.ends_with('\n'), "case=lf");
    stderr.split(": ").next().unwrap_or_default().to_owned()
}

/// One running daemon.
pub(crate) struct Daemon {
    child: Child,
    data_dir: PathBuf,
}

impl Daemon {
    /// Starts `latticed run` on `data_dir` and `port` and waits for its
    /// start line in the log.
    pub(crate) fn start(data_dir: &Path, port: u16) -> Self {
        let log = data_dir.join("logs").join("latticed.jsonl");
        let earlier = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .matches(STARTED)
            .count();
        let child = latticed()
            .arg("--data-dir")
            .arg(data_dir)
            .args(["run", "--bind", &loopback(port).to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn latticed");
        let daemon = Self {
            child,
            data_dir: data_dir.to_path_buf(),
        };
        daemon.wait_log_count(STARTED, earlier + 1);
        daemon
    }

    /// The daemon's active log file text.
    pub(crate) fn log(&self) -> String {
        std::fs::read_to_string(self.data_dir.join("logs").join("latticed.jsonl"))
            .unwrap_or_default()
    }

    /// Waits until the log holds `text` at least `count` times; a restart
    /// appends to the same log (LG-4).
    pub(crate) fn wait_log_count(&self, text: &str, count: usize) {
        let started = Instant::now();
        while self.log().matches(text).count() < count {
            assert!(started.elapsed() < DEADLINE, "case=log line {text:?}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Sends `signal` and waits for the exit; returns the status, stdout,
    /// and stderr.
    pub(crate) fn stop(mut self, signal: &str) -> (ExitStatus, String, String) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill")
            .args([&format!("-{signal}"), &pid])
            .status()
            .expect("kill");
        assert!(sent.success(), "case=signal sent");
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                break status;
            }
            assert!(started.elapsed() < DEADLINE, "case=exits after {signal}");
            thread::sleep(Duration::from_millis(20));
        };
        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(mut out) = self.child.stdout.take() {
            out.read_to_string(&mut stdout).expect("stdout");
        }
        if let Some(mut err) = self.child.stderr.take() {
            err.read_to_string(&mut stderr).expect("stderr");
        }
        (status, stdout, stderr)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Best effort: a test that already stopped the daemon left nothing.
        drop(self.child.kill());
        drop(self.child.wait());
    }
}
