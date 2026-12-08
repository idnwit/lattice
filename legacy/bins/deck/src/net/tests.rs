//! End to end (D66): the deck pairs with a worker through `lattice pair`, then links to it.
//!
//! Real processes on 127.0.0.1: `lattice-relay`, `latticed-proc`, `latticed --relay udp://…`,
//! and the `lattice pair` CLI. The deck is this crate's [`DeckNet`]: direct only, registered
//! at no relay, as the GUI binds it. It connects to the worker's contact (the worker's relay)
//! through the one connect method. The binaries are built with `cargo build` first.

use super::*;
use lattice_sync_proto::HostPort;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio::time::{Instant, timeout};

/// Upper bound for one step.
const STEP: Duration = Duration::from_secs(30);

/// Child processes, killed on drop so a failed test leaves none behind.
struct Procs {
    dir: PathBuf,
    children: Vec<Child>,
}

impl Drop for Procs {
    fn drop(&mut self) {
        for child in &mut self.children {
            drop(child.kill());
            drop(child.wait());
        }
        drop(std::fs::remove_dir_all(&self.dir));
    }
}

/// The cargo output dir of this test binary (`target/debug`): the first ancestor with a
/// `build` dir.
fn out_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .find(|d| {
            d.join("build").is_dir()
                && d.file_name()
                    .is_some_and(|n| n == "debug" || n == "release")
        })
        .expect("a cargo output dir")
        .to_path_buf()
}

/// Builds the four binaries next to this test's dependencies.
fn build() -> PathBuf {
    let out = out_dir();
    let mut cmd = Command::new(env!("CARGO"));
    cmd.args(["build", "--quiet", "--locked"]);
    for p in ["latticed", "latticed-proc", "lattice", "lattice-relay"] {
        cmd.args(["-p", p]);
    }
    cmd.arg("--target-dir").arg(out.parent().unwrap());
    if out.ends_with("release") {
        cmd.arg("--release");
    }
    assert!(
        cmd.status().unwrap().success(),
        "cargo build of the binaries"
    );
    out
}

fn free_port() -> u16 {
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.local_addr().unwrap().port()
}

/// The isolated environment of the worker processes.
fn env<'a>(cmd: &'a mut Command, dir: &Path) -> &'a mut Command {
    cmd.env("LATTICE_PROC_SOCK", dir.join("p.sock"))
        .env("LATTICE_DATA_DIR", dir.join("worker-data"))
        .env("TMPDIR", dir.join("tmp"))
        .env_remove("XDG_RUNTIME_DIR")
        .env("HOME", dir)
        .env("SHELL", "/bin/sh")
        .env("LATTICE_ADVERTISE_IP", "127.0.0.1")
        .env_remove("LATTICE_RELAY")
        .env_remove("LATTICE_CONFIG")
        .stdout(Stdio::null())
}

impl Procs {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("lt-net-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        Self {
            dir,
            children: Vec::new(),
        }
    }

    /// Starts a relay; returns its `host:port` once its key file exists and it had a moment
    /// to bind.
    async fn relay(&mut self, out: &Path, name: &str) -> HostPort {
        let port = free_port();
        let key = self.dir.join(format!("{name}.key"));
        let child = Command::new(out.join("lattice-relay"))
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--key")
            .arg(&key)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.children.push(child);
        let deadline = Instant::now() + STEP;
        while !key.exists() {
            assert!(Instant::now() < deadline, "lattice-relay did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        format!("127.0.0.1:{port}").parse().unwrap()
    }

    /// Starts `latticed-proc`, then `latticed` with `relay`; returns once its control socket
    /// answers.
    async fn worker(&mut self, out: &Path, relay: &HostPort) {
        let proc = env(&mut Command::new(out.join("latticed-proc")), &self.dir)
            .spawn()
            .unwrap();
        self.children.push(proc);
        let mut cmd = Command::new(out.join("latticed"));
        let listen = format!("127.0.0.1:{}", free_port());
        let url = format!("udp://{relay}");
        env(&mut cmd, &self.dir).args(["--relay", &url, "--listen", &listen]);
        cmd.arg("--proc-sock").arg(self.dir.join("p.sock"));
        self.children.push(cmd.spawn().unwrap());
        let sock = self.dir.join("worker-data/worker/latticed.sock");
        let deadline = Instant::now() + STEP;
        while std::os::unix::net::UnixStream::connect(&sock).is_err() {
            assert!(Instant::now() < deadline, "latticed did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// `lattice pair`: the connect info it prints (D66; specs/core/01-connectivity.md, CLI rule 1).
    fn pair_cli(&self, out: &Path) -> String {
        let mut cli = Command::new(out.join("lattice"));
        let done = env(&mut cli, &self.dir)
            .args(["pair", "--name", "build-01"])
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(done.status.success(), "lattice pair failed");
        String::from_utf8(done.stdout).unwrap().trim().to_owned()
    }
}

/// The deck: no relay, a fresh data dir; the transport binds direct only.
async fn deck(procs: &Procs) -> DeckNet {
    let files = DeckFiles::at(procs.dir.join("deck-data/deck")).unwrap();
    DeckNet::bind(files).await.unwrap()
}

/// D66: pair through `lattice pair`, link through the worker's relay, and check nothing about
/// a relay was written on the deck. The connect info is single use.
#[tokio::test]
async fn a_direct_deck_pairs_with_a_relay_worker_and_links() {
    let out = build();
    let mut procs = Procs::new("pair");
    let relay = procs.relay(&out, "worker-relay").await;
    procs.worker(&out, &relay).await;
    let net = deck(&procs).await;

    let text = procs.pair_cli(&out);
    let info = lattice_deck_core::parse_connect_info(&text).unwrap();
    assert_eq!(
        info.contact().at(),
        &relay,
        "the worker hands out its relay"
    );

    // A wrong pair-key is refused and leaves the pairing open.
    let wrong = ConnectInfo::new(
        info.contact().clone(),
        info.pair_id(),
        lattice_sync_proto::PairKey::new([1; 32]),
    );
    let denied = timeout(STEP, net.pair(&wrong)).await.unwrap();
    assert_eq!(denied.unwrap_err(), "pair.denied");

    let worker = timeout(STEP, net.pair(&info)).await.unwrap().unwrap();
    assert!(!worker.name.is_empty(), "the worker sent its name");
    assert_eq!(worker.contact.at(), &relay);

    // The same connect info a second time: used.
    let again = timeout(STEP, net.pair(&info)).await.unwrap();
    assert_eq!(again.unwrap_err(), "pair.denied");

    let deadline = Instant::now() + STEP;
    let link = loop {
        match timeout(Duration::from_secs(10), net.dial(&worker)).await {
            Ok(Ok(link)) => break link,
            other => assert!(Instant::now() < deadline, "no link: {:?}", other.err()),
        }
    };
    assert_eq!(link.path().kind(), lattice_transport::PathKind::Relay);

    // D66: the deck keeps no relay setting and writes none.
    let settings = procs.dir.join("deck-data/deck/settings.toml");
    let text = std::fs::read_to_string(settings).unwrap_or_default();
    assert!(!text.contains("relay"), "no relay written: {text}");
}
