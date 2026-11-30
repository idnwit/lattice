//! ROADMAP M2.9, M1.9 and M1.4c: pairing end to end, then `latticed` restarts mid-session
//! and the instance survives.
//!
//! Real processes on 127.0.0.1: `latticed-proc`, `latticed` (relay `none`) twice, and the
//! `lattice add-deck` CLI. The deck is in-process (`lattice-deck-core` over QUIC, as the deck
//! GUI runs it): it makes an invite, serves the pairing, saves the worker's contact, and
//! dials the worker there (specs/01-pairing.md, Invite flow). The deck keeps the version it
//! held before the restart and resumes with it (06-apps.md, Sync to viewers rules 3–5,
//! 10–11).
//!
//! The daemons and the CLI are built with `cargo build` first, into this test's target dir: a
//! test only gets its own package's binaries. That build reaches the worker binaries
//! (`latticed`, `latticed-proc`, `lattice`) at run time only, as processes: no code edge, so
//! brickie does not see it and `deck-core` keeps no road to `worker` or `proc-ipc`.

#![expect(clippy::disallowed_types, reason = "test fake")]

// Inside a `cfg(test)` module so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod restart {
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    use lattice_app::{AppId, InstanceId, InstancePhase, InstanceRecord, Replica};
    use lattice_app_terminal::{Input, TermParams, TermState, TerminalApiClient};
    use lattice_deck_core::{
        DeckHost, PairedWorker, PairingServer, PendingInvite, StateUpdate, WorkerLink,
        serve_pairings,
    };
    use lattice_key::{NodeKey, SecretKeyBytes};
    use lattice_quic::{QuicConfig, QuicConn, QuicTransport};
    use tokio::time::{Instant, timeout_at};

    /// Upper bound for one step (a debug build compiles the terminal runner at boot).
    const STEP: Duration = Duration::from_secs(60);
    /// Typed before the restart; the shell prints `one-42`.
    const FIRST: &[u8] = b"echo one-$((40+2))\r";
    /// Typed after the restart; the shell prints `two-42`.
    const SECOND: &[u8] = b"echo two-$((40+2))\r";

    /// Child daemons, killed on drop so a failed test leaves none behind.
    struct Daemons {
        dir: PathBuf,
        proc: Child,
        worker: Option<Child>,
        bins: Bins,
        /// The worker's UDP port.
        port: u16,
    }

    struct Bins {
        latticed: PathBuf,
        proc: PathBuf,
        cli: PathBuf,
    }

    impl Drop for Daemons {
        fn drop(&mut self) {
            for child in self.worker.iter_mut().chain([&mut self.proc]) {
                drop(child.kill());
                drop(child.wait());
            }
            drop(std::fs::remove_dir_all(&self.dir));
        }
    }

    /// Builds `latticed`, `latticed-proc` and the `lattice` CLI into this test's profile dir.
    fn build_daemons() -> Bins {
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
        // `--locked` as in the gate. No feature flags: none of the three declares features.
        cmd.args([
            "build",
            "--quiet",
            "--locked",
            "-p",
            "latticed",
            "-p",
            "latticed-proc",
            "-p",
            "lattice",
        ])
        .arg("--target-dir")
        .arg(target_dir);
        if let Some(triple) = triple {
            cmd.arg("--target").arg(triple);
        }
        if out.ends_with("release") {
            cmd.arg("--release");
        }
        assert!(
            cmd.status().unwrap().success(),
            "cargo build of the daemons and the CLI"
        );
        Bins {
            latticed: out.join("latticed"),
            proc: out.join("latticed-proc"),
            cli: out.join("lattice"),
        }
    }

    fn deck_key() -> NodeKey {
        NodeKey::from_secret(SecretKeyBytes::new([7; 32]))
    }

    /// Starts `latticed-proc` in a fresh scratch dir. The worker has no deck yet.
    fn start_proc() -> Daemons {
        let bins = build_daemons();
        let dir = std::env::temp_dir().join(format!("lt-restart-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        let proc = env(&mut Command::new(&bins.proc), &dir).spawn().unwrap();
        // A port the OS just gave out; `latticed` binds it on both starts.
        let port = std::net::UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        Daemons {
            dir,
            proc,
            worker: None,
            bins,
            port,
        }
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
        /// (Re)starts `latticed` with relay `none` on its port; returns once its control
        /// socket answers.
        async fn start_worker(&mut self) {
            let sock = self.dir.join("data/worker/latticed.sock");
            drop(std::fs::remove_file(&sock));
            let mut cmd = Command::new(&self.bins.latticed);
            let listen = format!("127.0.0.1:{}", self.port);
            env(&mut cmd, &self.dir).args(["--relay", "none", "--listen", &listen]);
            cmd.arg("--proc-sock").arg(self.dir.join("p.sock"));
            self.worker = Some(cmd.spawn().unwrap());
            let deadline = Instant::now() + STEP;
            while std::os::unix::net::UnixStream::connect(&sock).is_err() {
                assert!(Instant::now() < deadline, "latticed did not start");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }

        /// Kills `latticed` only; `latticed-proc` and the shell keep running.
        fn kill_worker(&mut self) {
            let mut worker = self.worker.take().unwrap();
            worker.kill().unwrap();
            worker.wait().unwrap();
        }
    }

    /// The deck side of pairing: an invite at a fresh endpoint, then `lattice add-deck` with
    /// the code on stdin. Returns the worker the deck saved and the CLI's output.
    async fn pair(daemons: &Daemons) -> (PairedWorker, String) {
        let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let transport = QuicTransport::bind(QuicConfig::direct(deck_key(), bind).unwrap())
            .await
            .unwrap();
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
        let at = lattice_sync_proto::HostPort::from_addr(transport.local_addr().unwrap()).unwrap();
        let contact = lattice_sync_proto::Contact::new(deck_key().node_id(), at);
        invite.registered(contact);
        let code = invite.code().unwrap();
        server.set_invite(invite);
        let mut cli = Command::new(&daemons.bins.cli);
        env(&mut cli, &daemons.dir)
            .args(["add-deck", "--name", "build-01"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = cli.spawn().unwrap();
        // The code goes on stdin only (CLI rule 1).
        let mut stdin = child.stdin.take().unwrap();
        std::io::Write::write_all(&mut stdin, format!("{code}\n").as_bytes()).unwrap();
        drop(stdin);
        let cli = tokio::task::spawn_blocking(move || child.wait_with_output().unwrap());
        let sleep = || tokio::time::sleep(lattice_sync_proto::PAIR_TIMEOUT);
        let out = tokio::select! {
            e = serve_pairings(&transport, server, sleep) => panic!("deck stopped: {e:?}"),
            out = cli => out.unwrap(),
        };
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "add-deck failed: {text}");
        let worker = saved
            .lock()
            .unwrap()
            .clone()
            .expect("the deck saved the worker");
        (worker, text)
    }

    /// Dials `worker` at its saved contact until a link opens (the daemon may still bind).
    async fn open_link(worker: &PairedWorker) -> WorkerLink<QuicConn> {
        // Relay `none`: the contact's `host:port` is the worker itself (an IP literal).
        let at = worker.contact.at();
        let ip = at.host().ip().expect("relay none gives an ip:port contact");
        let addr = SocketAddr::new(ip, at.port());
        let deadline = Instant::now() + STEP;
        loop {
            let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
            let transport = QuicTransport::bind(QuicConfig::direct(deck_key(), bind).unwrap())
                .await
                .unwrap();
            transport.add_peer(worker.id(), addr).await;
            let host = DeckHost::new(transport);
            let open = host.open_link(worker.id());
            if let Ok(Ok(link)) = tokio::time::timeout(Duration::from_secs(5), open).await {
                return link;
            }
            assert!(Instant::now() < deadline, "no link to the worker");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// What the deck holds: the instance state and the `worker/apps` records.
    #[derive(Default)]
    struct Deck {
        state: Replica<TermState>,
        records: Vec<InstanceRecord>,
        /// Kind of each state update, in order: `true` for a full state.
        updates: Vec<bool>,
    }

    impl Deck {
        /// Reads messages until `done` holds; panics after [`STEP`].
        async fn pump(&mut self, link: &mut WorkerLink<QuicConn>, done: impl Fn(&Self) -> bool) {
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
                    }
                    continue;
                }
                self.updates
                    .push(matches!(update, StateUpdate::Full { .. }));
                update.apply_to(&mut self.state);
            }
        }

        /// Every row, scrollback first, trimmed.
        fn rows(&self) -> Vec<String> {
            let s = self.state.state();
            let rows = s.scrollback().iter().chain(s.screen().iter());
            rows.map(|r| r.get().text().trim_end().to_owned()).collect()
        }

        fn count(&self, line: &str) -> usize {
            self.rows().iter().filter(|r| *r == line).count()
        }

        /// True once `line` shows and the next prompt follows it: the shell is idle.
        fn idle_after(&self, line: &str) -> bool {
            let rows = self.rows();
            let mut after = rows.iter().skip_while(|r| *r != line).skip(1);
            after.any(|r| !r.is_empty())
        }

        fn phase(&self, iid: InstanceId) -> Option<InstancePhase> {
            let record = self.records.iter().find(|r| r.iid() == iid)?;
            Some(record.phase())
        }
    }

    async fn subscribe(link: &mut WorkerLink<QuicConn>, iid: InstanceId, have: Option<u64>) {
        link.subscribe("worker/apps".parse().unwrap())
            .await
            .unwrap();
        let stream = format!("inst/{iid}/state").parse().unwrap();
        link.subscribe_at(stream, have).await.unwrap();
    }

    async fn type_line(link: &mut WorkerLink<QuicConn>, iid: InstanceId, line: &[u8]) {
        let client = TerminalApiClient::new(link.caller(iid));
        // Not awaited: the shell's echo arrives as state.
        drop(client.input(Input::new(line.to_vec())));
        link.flush_calls().await.unwrap();
    }

    /// Boot 1: creates a terminal, runs one command, returns what the deck holds.
    async fn first_boot(link: &mut WorkerLink<QuicConn>, dir: &Path) -> (InstanceId, Deck) {
        let app = AppId::try_new(lattice_app_terminal::APP_ID).unwrap();
        let builtin = lattice_builtin_apps::by_id(app.as_str()).unwrap();
        let cwd = dir.to_string_lossy().into_owned();
        let params = lattice_state::encode(&TermParams::new(cwd).with_size(80, 24)).unwrap();
        let package = (builtin.package(), builtin.bytes);
        let iid = link.create(app, package, params, "restart".to_owned());
        let iid = tokio::time::timeout(STEP, iid).await.unwrap().unwrap();
        let mut deck = Deck::default();
        subscribe(link, iid, None).await;
        // The runner binds the shell on its first output; type only after the prompt shows.
        deck.pump(link, |d| d.rows().iter().any(|r| !r.is_empty()))
            .await;
        type_line(link, iid, FIRST).await;
        deck.pump(link, |d| d.idle_after("one-42")).await;
        (iid, deck)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_paired_instance_survives_a_latticed_restart() {
        let mut daemons = start_proc();
        daemons.start_worker().await;
        let (worker, out) = pair(&daemons).await;
        // specs/01-pairing.md, CLI rules 2–3, rule 9: both sides hold the other.
        assert!(out.contains("paired with deck \"test-deck\""), "out={out}");
        assert_eq!(worker.name, "build-01");
        let want = format!("127.0.0.1:{}", daemons.port);
        assert_eq!(
            worker.contact.at().to_string(),
            want,
            "the worker's contact"
        );
        let decks = std::fs::read_to_string(daemons.dir.join("data/worker/decks")).unwrap();
        assert!(
            decks.contains(&deck_key().node_id().to_string()),
            "allowlisted"
        );
        let mut link = open_link(&worker).await;
        let (iid, mut after) = first_boot(&mut link, &daemons.dir).await;
        let held = after.state.version().unwrap();
        let rows_before = after.rows();

        daemons.kill_worker();
        drop(link);
        daemons.start_worker().await;
        // Same node key after the restart: the dial pins `worker.id`.
        let mut link = open_link(&worker).await;

        // The deck resumes with its pre-restart version: it gets the full state, never deltas.
        after.updates.clear();
        after.records.clear();
        subscribe(&mut link, iid, Some(held)).await;
        after
            .pump(&mut link, |d| {
                !d.updates.is_empty() && !d.records.is_empty()
            })
            .await;
        assert_eq!(
            after.updates.first(),
            Some(&true),
            "first update is a full state"
        );
        let version = after.state.version().unwrap();
        assert!(version > held, "version={version} held={held}");

        // Same iid, same screen; replay wrote nothing to the PTY, so the output shows once.
        assert_eq!(after.phase(iid), Some(InstancePhase::Running), "no gap");
        assert_eq!(after.rows(), rows_before, "the screen survives");
        assert_eq!(after.count("one-42"), 1);

        // The shell is the same process and stays live: output after the restart arrives too.
        type_line(&mut link, iid, SECOND).await;
        after.pump(&mut link, |d| d.count("two-42") == 1).await;
        assert_eq!(after.count("one-42"), 1, "output is complete");
    }
}
