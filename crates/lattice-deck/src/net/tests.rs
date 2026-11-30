//! End to end (ROADMAP M2.13; D54): a worker in relay mode pairs with a deck in relay mode
//! through local `lattice-relay`s, then the deck links to it.
//!
//! Real processes on 127.0.0.1: `lattice-relay` (one or two), `latticed-proc`, `latticed
//! --relay udp://…`, and `lattice add-deck`. The deck is this crate's [`DeckNet`], bound from
//! a `deck/settings.toml` with `lattice.connectivity.relay`, serving pairings with
//! `lattice-deck-core` as the GUI does. The binaries are built with `cargo build` first.

#![expect(clippy::disallowed_types, reason = "test fake")]

use super::*;
use lattice_deck_core::{PairingServer, PendingInvite, random_secret, serve_pairings};
use lattice_sync_proto::{Invite, PAIR_TIMEOUT};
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

    /// `lattice add-deck` with `code` on stdin; its output once it exits.
    fn add_deck(&self, out: &Path, code: &str) -> tokio::task::JoinHandle<std::process::Output> {
        let mut cli = Command::new(out.join("lattice"));
        env(&mut cli, &self.dir)
            .args(["add-deck", "--name", "build-01"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = cli.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        std::io::Write::write_all(&mut stdin, format!("{code}\n").as_bytes()).unwrap();
        drop(stdin);
        tokio::task::spawn_blocking(move || child.wait_with_output().unwrap())
    }
}

/// The deck: `deck/settings.toml` names `relay`; the transport binds from it.
async fn deck(procs: &Procs, relay: &HostPort) -> DeckNet {
    let files = DeckFiles::at(procs.dir.join("deck-data/deck")).unwrap();
    let settings = format!("[user]\nlattice.connectivity.relay = \"udp://{relay}\"\n");
    std::fs::write(procs.dir.join("deck-data/deck/settings.toml"), settings).unwrap();
    DeckNet::bind(files).await.unwrap()
}

/// Pairs through `lattice add-deck`: the worker the deck saved.
async fn pair(procs: &Procs, out: &Path, net: &DeckNet) -> PairedWorker {
    let contact = timeout(STEP, net.contact()).await.unwrap().unwrap();
    let mut invite = PendingInvite::new(random_secret().unwrap());
    invite.registered(contact);
    let code = invite.code().unwrap();
    let saved = std::sync::Mutex::new(None);
    let (mut server, _invites) = PairingServer::new(
        "test-deck".to_owned(),
        |w: &PairedWorker| {
            *saved.lock().unwrap() = Some(w.clone());
            Ok(())
        },
        |_: &PairedWorker| {},
    );
    server.set_invite(invite);
    let cli = procs.add_deck(out, &code);
    let sleep = || tokio::time::sleep(PAIR_TIMEOUT);
    let done = tokio::select! {
        e = serve_pairings(net.transport().as_ref(), server, sleep) => panic!("deck stopped: {e:?}"),
        done = cli => done.unwrap(),
    };
    let text = String::from_utf8_lossy(&done.stdout).into_owned();
    assert!(done.status.success(), "add-deck failed: {text}");
    saved
        .into_inner()
        .unwrap()
        .expect("the deck saved the worker")
}

/// Pairs, checks both addresses are relay addresses, links, and checks the pins.
async fn relay_deck_pairs_and_links(name: &str, separate_relays: bool) {
    let out = build();
    let mut procs = Procs::new(name);
    let worker_relay = procs.relay(&out, "worker-relay").await;
    let deck_relay = if separate_relays {
        procs.relay(&out, "deck-relay").await
    } else {
        worker_relay.clone()
    };
    procs.worker(&out, &worker_relay).await;
    let net = deck(&procs, &deck_relay).await;

    let contact = timeout(STEP, net.contact()).await.unwrap().unwrap();
    assert_eq!(
        contact.at(),
        &deck_relay,
        "relay first: the deck hands out its relay"
    );
    let code = {
        let mut i = PendingInvite::new(random_secret().unwrap());
        i.registered(contact.clone());
        i.code().unwrap()
    };
    assert_eq!(
        Invite::decode(&code).unwrap().deck(),
        net.transport.local_id()
    );

    let worker = pair(&procs, &out, &net).await;
    assert_eq!(
        worker.contact.at(),
        &worker_relay,
        "the worker hands out its relay"
    );

    let deadline = Instant::now() + STEP;
    let link = loop {
        match timeout(Duration::from_secs(10), net.dial(&worker)).await {
            Ok(Ok(link)) => break link,
            other => assert!(Instant::now() < deadline, "no link: {:?}", other.err()),
        }
    };
    assert_eq!(link.path().kind(), lattice_transport::PathKind::Relay);

    let settings = net.files.settings();
    assert!(settings.pin(&deck_relay).is_some(), "home relay pinned");
    assert!(settings.pin(&worker_relay).is_some(), "worker relay pinned");
}

/// D54: deck and worker on different relays; each registers at the other's to dial.
#[tokio::test]
async fn a_relay_worker_pairs_with_a_relay_deck_on_another_relay_and_links() {
    relay_deck_pairs_and_links("two", true).await;
}

/// D54: deck and worker share one relay; the deck dials through its home registration.
#[tokio::test]
async fn a_relay_worker_pairs_with_a_relay_deck_on_the_same_relay_and_links() {
    relay_deck_pairs_and_links("one", false).await;
}
