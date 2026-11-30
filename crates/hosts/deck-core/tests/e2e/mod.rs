//! Shared helpers of the end-to-end tests (`restart.rs`, `relay.rs`): real worker daemons on
//! 127.0.0.1 and an in-process deck (`lattice-deck-core` over QUIC, as the deck GUI runs it).
//!
//! The daemons, the CLI and the relay are built with `cargo build` first, into this test's
//! target dir: a test only gets its own package's binaries. That build reaches the worker
//! binaries (`latticed`, `latticed-proc`, `lattice`) and `lattice-relay` at run time only, as
//! processes: no code edge, so brickie does not see it and `deck-core` keeps no road to
//! `worker` or `proc-ipc`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use lattice_app::{AppId, AppsAction, InstanceId, InstancePhase, InstanceRecord, Replica};
use lattice_app_terminal::{Input, TermParams, TermState, TerminalApiClient};
use lattice_deck_core::{PairedWorker, PairingServer, PendingInvite, StateUpdate, WorkerLink};
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_quic::{QuicConn, QuicTransport};
use lattice_sync_proto::Contact;
use tokio::time::{Instant, timeout_at};

/// Upper bound for one step (a debug build compiles the terminal runner at boot).
pub(crate) const STEP: Duration = Duration::from_secs(60);

/// Child daemons, killed on drop so a failed test leaves none behind.
pub(crate) struct Daemons {
    pub(crate) dir: PathBuf,
    /// The cargo output dir that holds the built binaries.
    out: PathBuf,
    proc: Child,
    worker: Option<Child>,
    /// The local `lattice-relay`, killed last.
    relay_child: Option<Child>,
    /// The worker's UDP port.
    pub(crate) port: u16,
    /// The local relay's address; `None` with relay `none`.
    pub(crate) relay: Option<SocketAddr>,
}

/// Where the worker registers.
#[expect(
    dead_code,
    reason = "each test file that includes `e2e` builds one variant"
)]
pub(crate) enum Relay {
    /// Relay `none`: the worker's contact is its own `127.0.0.1:<port>`.
    None,
    /// A `lattice-relay` on 127.0.0.1, started for this test.
    Local,
}

impl Drop for Daemons {
    fn drop(&mut self) {
        let children = self.worker.iter_mut().chain([&mut self.proc]);
        for child in children.chain(self.relay_child.iter_mut()) {
            drop(child.kill());
            drop(child.wait());
        }
        drop(std::fs::remove_dir_all(&self.dir));
    }
}

/// Builds `latticed`, `latticed-proc`, the `lattice` CLI and `lattice-relay` into this test's
/// profile dir; returns that dir.
fn build_daemons() -> PathBuf {
    // The test binary sits in the build dir: `<dir>[/<triple>]/<profile>/deps/restart-<hash>`,
    // or with cargo's newer layout `<dir>[/<triple>]/<profile>/build/<pkg>/<hash>/out/…`.
    // This assumes the default build dir, which is the target dir (no `build.build-dir`).
    let exe = std::env::current_exe().unwrap();
    let out = exe
        .ancestors()
        .find(|d| d.ends_with("deps") || d.ends_with("build"))
        .and_then(Path::parent)
        .expect("the test binary sits under <target>[/<triple>]/<profile>");
    // Cargo marks the target dir root with `CACHEDIR.TAG`; one level more is a target triple.
    let above = out.parent().unwrap();
    let (target_dir, triple) = if above.join("CACHEDIR.TAG").is_file() {
        (above, None)
    } else {
        (above.parent().unwrap(), above.file_name())
    };
    let mut cmd = Command::new(env!("CARGO"));
    // `--locked` as in the gate. No feature flags: none of the four declares features.
    cmd.args(["build", "--quiet", "--locked"]);
    for p in ["latticed", "latticed-proc", "lattice", "lattice-relay"] {
        cmd.args(["-p", p]);
    }
    cmd.arg("--target-dir").arg(target_dir);
    if let Some(triple) = triple {
        cmd.arg("--target").arg(triple);
    }
    if out.ends_with("release") {
        cmd.arg("--release");
    }
    assert!(
        cmd.status().unwrap().success(),
        "cargo build of the daemons, the CLI and the relay"
    );
    out.to_path_buf()
}

pub(crate) fn deck_key() -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([7; 32]))
}

/// A port the OS just gave out.
fn free_port() -> u16 {
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.local_addr().unwrap().port()
}

/// The isolated environment of both daemons.
fn env<'a>(cmd: &'a mut Command, dir: &Path) -> &'a mut Command {
    cmd.env("LATTICE_PROC_SOCK", dir.join("p.sock"))
        .env("LATTICE_DATA_DIR", dir.join("data"))
        .env("TMPDIR", dir.join("tmp"))
        .env_remove("XDG_RUNTIME_DIR")
        .env("HOME", dir)
        .env("SHELL", "/bin/sh")
        // The shell outlives the dir by a moment on hang-up: no history file to write.
        .env("HISTFILE", "/dev/null")
        // The worker's contact is `127.0.0.1:<port>` (specs/01-pairing.md, Addresses).
        .env("LATTICE_ADVERTISE_IP", "127.0.0.1")
        .env_remove("LATTICE_RELAY")
        .env_remove("LATTICE_CONFIG")
        .stdout(Stdio::null())
}

impl Daemons {
    /// Starts `latticed-proc` (and with [`Relay::Local`] a relay) in a fresh scratch dir named
    /// after `name` (keep it short: the control socket path must fit the 103-byte unix socket
    /// limit of macOS). The worker has no deck yet.
    pub(crate) async fn start(name: &str, relay: Relay) -> Self {
        let out = build_daemons();
        let dir = std::env::temp_dir().join(format!("lt-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        let proc = env(&mut Command::new(out.join("latticed-proc")), &dir)
            .spawn()
            .unwrap();
        let mut daemons = Self {
            dir,
            out,
            proc,
            worker: None,
            relay_child: None,
            // `latticed` binds it on every start.
            port: free_port(),
            relay: None,
        };
        if let Relay::Local = relay {
            daemons.relay = Some(daemons.start_relay().await);
        }
        daemons
    }

    /// Starts `lattice-relay` on a fresh port; returns its address once it holds that port
    /// (a test bind there fails). It lives as long as these daemons.
    async fn start_relay(&mut self) -> SocketAddr {
        let port = free_port();
        let key = self.dir.join("relay.key");
        let child = Command::new(self.out.join("lattice-relay"))
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--key")
            .arg(&key)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.relay_child = Some(child);
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let deadline = Instant::now() + STEP;
        // The relay binds without `SO_REUSEADDR`: once it holds the port, a bind there fails.
        while std::net::UdpSocket::bind(addr).is_ok() {
            assert!(Instant::now() < deadline, "lattice-relay did not bind");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        addr
    }

    /// (Re)starts `latticed` on its port, with relay `none` or `udp://<the local relay>`;
    /// returns once its control socket answers.
    pub(crate) async fn start_worker(&mut self) {
        let sock = self.dir.join("data/worker/latticed.sock");
        drop(std::fs::remove_file(&sock));
        let mut cmd = Command::new(self.out.join("latticed"));
        let listen = format!("127.0.0.1:{}", self.port);
        let relay = self
            .relay
            .map_or("none".to_owned(), |r| format!("udp://{r}"));
        env(&mut cmd, &self.dir).args(["--relay", &relay, "--listen", &listen]);
        cmd.arg("--proc-sock").arg(self.dir.join("p.sock"));
        self.worker = Some(cmd.spawn().unwrap());
        let deadline = Instant::now() + STEP;
        while std::os::unix::net::UnixStream::connect(&sock).is_err() {
            assert!(Instant::now() < deadline, "latticed did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Kills `latticed` only; `latticed-proc` and the shell keep running.
    pub(crate) fn kill_worker(&mut self) {
        let mut worker = self.worker.take().unwrap();
        worker.kill().unwrap();
        worker.wait().unwrap();
    }

    /// The deck side of pairing: an invite for `contact` (the deck's, on `transport`), then
    /// `lattice add-deck` with the code on stdin. Returns the worker the deck saved. Checks
    /// both sides hold the other (specs/01-pairing.md, CLI rules 2–3, rule 9).
    pub(crate) async fn pair(&self, transport: &QuicTransport, contact: Contact) -> PairedWorker {
        let saved = std::sync::Mutex::new(None);
        let (mut server, _invites) = PairingServer::new(
            "test-deck".to_owned(),
            |w: &PairedWorker| {
                *saved.lock().unwrap() = Some(w.clone());
                Ok(())
            },
            |_: &PairedWorker| {},
        );
        let secret = lattice_sync_proto::PairSecret::new([3; 32]);
        let mut invite = PendingInvite::new(secret);
        invite.registered(contact);
        let code = invite.code().unwrap();
        server.set_invite(invite);
        let mut cli = Command::new(self.out.join("lattice"));
        env(&mut cli, &self.dir)
            .args(["add-deck", "--name", "build-01"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut cli = Killed(cli.spawn().unwrap());
        // The code goes on stdin only (CLI rule 1).
        let mut stdin = cli.0.stdin.take().unwrap();
        std::io::Write::write_all(&mut stdin, format!("{code}\n").as_bytes()).unwrap();
        drop(stdin);
        let sleep = || tokio::time::sleep(lattice_sync_proto::PAIR_TIMEOUT);
        let status = tokio::select! {
            e = lattice_deck_core::serve_pairings(transport, server, sleep) => panic!("deck stopped: {e:?}"),
            status = tokio::time::timeout(STEP, cli.exited()) => status.expect("add-deck did not exit"),
        };
        // It printed a few lines and exited: the pipe holds them all.
        let mut text = String::new();
        let mut stdout = cli.0.stdout.take().unwrap();
        std::io::Read::read_to_string(&mut stdout, &mut text).unwrap();
        assert!(status.success(), "add-deck failed: {text}");
        let worker = saved
            .into_inner()
            .unwrap()
            .expect("the deck saved the worker");
        assert!(
            text.contains("paired with deck \"test-deck\""),
            "out={text}"
        );
        assert_eq!(worker.name, "build-01");
        let decks = std::fs::read_to_string(self.dir.join("data/worker/decks")).unwrap();
        assert!(
            decks.contains(&deck_key().node_id().to_string()),
            "allowlisted"
        );
        worker
    }
}

/// A child process, killed on drop so a failed or timed-out wait leaves none behind.
struct Killed(Child);

impl Killed {
    /// Waits for the child to exit without blocking the runtime.
    async fn exited(&mut self) -> std::process::ExitStatus {
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Drop for Killed {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// What the deck holds: the instance state and the `worker/apps` records.
#[derive(Default)]
pub(crate) struct Deck {
    pub(crate) state: Replica<TermState>,
    pub(crate) records: Vec<InstanceRecord>,
    /// Kind of each state update, in order: `true` for a full state.
    pub(crate) updates: Vec<bool>,
    /// Full `worker/apps` lists received.
    pub(crate) lists: usize,
}

impl Deck {
    /// Reads messages until `done` holds; panics after [`STEP`].
    pub(crate) async fn pump(
        &mut self,
        link: &mut WorkerLink<QuicConn>,
        done: impl Fn(&Self) -> bool,
    ) {
        let deadline = Instant::now() + STEP;
        let apps = "worker/apps".parse().unwrap();
        while !done(self) {
            let msg = timeout_at(deadline, link.next_message()).await;
            let msg = msg.expect("deck waited too long").unwrap();
            let Some((stream, update)) = StateUpdate::from_message(msg, &link.worker()) else {
                continue;
            };
            if stream == apps {
                if let StateUpdate::Full { bytes, .. } = update {
                    self.records = InstanceRecord::decode_list(&bytes).unwrap();
                    self.lists += 1;
                }
                continue;
            }
            self.updates
                .push(matches!(update, StateUpdate::Full { .. }));
            update.apply_to(&mut self.state);
        }
    }

    /// Every row, scrollback first, trimmed.
    pub(crate) fn rows(&self) -> Vec<String> {
        let s = self.state.state();
        let rows = s.scrollback().iter().chain(s.screen().iter());
        rows.map(|r| r.get().text().trim_end().to_owned()).collect()
    }

    pub(crate) fn count(&self, line: &str) -> usize {
        self.rows().iter().filter(|r| *r == line).count()
    }

    /// True once `line` shows and the next prompt follows it: the shell is idle.
    pub(crate) fn idle_after(&self, line: &str) -> bool {
        let rows = self.rows();
        let mut after = rows.iter().skip_while(|r| *r != line).skip(1);
        after.any(|r| !r.is_empty())
    }

    /// The phase of `iid` in the last `worker/apps` list; `None` when it is not listed.
    pub(crate) fn phase(&self, iid: InstanceId) -> Option<InstancePhase> {
        let record = self.records.iter().find(|r| r.iid() == iid)?;
        Some(record.phase())
    }
}

pub(crate) async fn subscribe(link: &mut WorkerLink<QuicConn>, iid: InstanceId, have: Option<u64>) {
    link.subscribe("worker/apps".parse().unwrap())
        .await
        .unwrap();
    let stream = format!("inst/{iid}/state").parse().unwrap();
    link.subscribe_at(stream, have).await.unwrap();
}

pub(crate) async fn type_line(link: &mut WorkerLink<QuicConn>, iid: InstanceId, line: &[u8]) {
    let client = TerminalApiClient::new(link.caller(iid));
    // Not awaited: the shell's echo arrives as state.
    drop(client.input(Input::new(line.to_vec())));
    link.flush_calls().await.unwrap();
}

/// Creates a terminal, types `line` once its prompt shows, and returns what the deck holds
/// once the shell printed `want` and is idle again.
pub(crate) async fn run_terminal(
    link: &mut WorkerLink<QuicConn>,
    dir: &Path,
    line: &[u8],
    want: &str,
) -> (InstanceId, Deck) {
    let app = AppId::try_new(lattice_app_terminal::APP_ID).unwrap();
    let builtin = lattice_builtin_apps::by_id(app.as_str()).unwrap();
    let cwd = dir.to_string_lossy().into_owned();
    let params = lattice_state::encode(&TermParams::new(cwd).with_size(80, 24)).unwrap();
    let package = (builtin.package(), builtin.bytes);
    let iid = link.create(app, package, params, "e2e".to_owned());
    let iid = tokio::time::timeout(STEP, iid).await.unwrap().unwrap();
    let mut deck = Deck::default();
    subscribe(link, iid, None).await;
    // The runner binds the shell on its first output; type only after the prompt shows.
    deck.pump(link, |d| d.rows().iter().any(|r| !r.is_empty()))
        .await;
    type_line(link, iid, line).await;
    deck.pump(link, |d| d.idle_after(want)).await;
    (iid, deck)
}

/// After a `latticed` restart, on a new `link`: the deck resumes `iid` with the version it
/// held and its screen as it was (`deck`, which saw `first` once); then `second` typed now
/// prints `second_out`. Returns what the deck holds then. 06-apps.md, Sync to viewers
/// rules 3–5, 10–11.
pub(crate) async fn resume_after_restart(
    link: &mut WorkerLink<QuicConn>,
    iid: InstanceId,
    mut deck: Deck,
    first: &str,
    (second, second_out): (&[u8], &str),
) -> Deck {
    let held = deck.state.version().unwrap();
    let rows_before = deck.rows();
    // The deck resumes with its pre-restart version: it gets the full state, never deltas.
    deck.updates.clear();
    deck.records.clear();
    subscribe(link, iid, Some(held)).await;
    deck.pump(link, |d| !d.updates.is_empty() && !d.records.is_empty())
        .await;
    assert_eq!(
        deck.updates.first(),
        Some(&true),
        "first update is a full state"
    );
    let version = deck.state.version().unwrap();
    assert!(version > held, "version={version} held={held}");

    // Same iid, same screen; replay wrote nothing to the PTY, so the output shows once.
    assert_eq!(deck.phase(iid), Some(InstancePhase::Running), "no gap");
    assert_eq!(deck.rows(), rows_before, "the screen survives");
    assert_eq!(deck.count(first), 1);

    // The shell is the same process and stays live: output after the restart arrives too.
    type_line(link, iid, second).await;
    deck.pump(link, |d| d.count(second_out) == 1).await;
    assert_eq!(deck.count(first), 1, "output is complete");
    deck
}

/// Sends `close` for `iid` and waits until a `worker/apps` list no longer holds it.
pub(crate) async fn close(link: &mut WorkerLink<QuicConn>, iid: InstanceId, deck: &mut Deck) {
    link.apps_action(AppsAction::Close { iid }).await.unwrap();
    let lists = deck.lists;
    deck.pump(link, |d| d.lists > lists && d.phase(iid).is_none())
        .await;
}
