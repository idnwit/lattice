//! Shared integration-test harness: the real `latticed-proc` binary on a
//! temp Unix socket, driven over `lattice-proc-ipc`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_arguments,
    dead_code,
    unreachable_pub,
    reason = "test harness helpers: a failure should abort the test; each test file uses a part"
)]

use lattice_proc_ipc::{
    Epoch, ExitStatus, JournalId, Offset, PROC_MIN_JOURNAL_BUDGET, ProcId, Reply, Request,
    SpawnSpec, decode_reply, encode_request,
};
use lattice_proc_wire::FrameDecoder;
use std::ffi::OsString;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Bound for startup, replies, reaping, and graceful exits.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Path of the built daemon binary.
pub fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_latticed-proc")
}

/// Builds the daemon command with piped stdout/stderr and the given env.
pub fn command(args: &[OsString], envs: &[(&str, &str)], removes: &[&str]) -> Command {
    let mut command = Command::new(binary());
    command
        .args(args)
        .envs(envs.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in removes {
        command.env_remove(name);
    }
    command
}

/// Runs the binary to completion and collects its output.
pub fn run_binary(args: &[OsString], envs: &[(&str, &str)], removes: &[&str]) -> Output {
    command(args, envs, removes).output().expect("run binary")
}

/// String arguments as `OsString` for `run_binary` and raw launches.
pub fn os_args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// The daemon child, killed and reaped when a test ends.
pub struct Daemon {
    pub child: Child,
    pub socket: PathBuf,
}

impl Daemon {
    /// Sends a signal to the daemon process.
    pub fn signal(&self, signo: i32) {
        lattice_proc_sys::signal_process(self.child.id(), signo).expect("signal daemon");
    }

    /// Waits for exit within [`TIMEOUT`], polling `try_wait`.
    pub fn wait_exit(&mut self) -> std::process::ExitStatus {
        wait_child(&mut self.child)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// Polls a child process until it exits or [`TIMEOUT`] passes.
pub fn wait_child(child: &mut Child) -> std::process::ExitStatus {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) => {}
            Err(error) => panic!("try_wait failed: {error}"),
        }
        assert!(Instant::now() < deadline, "child did not exit");
        thread::sleep(Duration::from_millis(5));
    }
}

/// One IPC client connection with buffered frame decoding.
pub struct Conn {
    pub sock: UnixStream,
    pub decoder: FrameDecoder,
}

impl Conn {
    /// Wraps a connected stream and applies bounded read/write timeouts.
    pub fn new(sock: UnixStream) -> Self {
        sock.set_read_timeout(Some(TIMEOUT)).expect("read timeout");
        sock.set_write_timeout(Some(TIMEOUT))
            .expect("write timeout");
        Self {
            sock,
            decoder: FrameDecoder::new(),
        }
    }

    /// Sends one request frame.
    pub fn send(&mut self, request: &Request) {
        let mut wire = Vec::new();
        encode_request(request, &mut wire).expect("encode request");
        self.write_raw(&wire);
    }

    /// Sends raw bytes.
    pub fn write_raw(&mut self, bytes: &[u8]) {
        self.sock.write_all(bytes).expect("write socket");
    }

    /// Encodes a request frame without sending it.
    pub fn frame(request: &Request) -> Vec<u8> {
        let mut wire = Vec::new();
        encode_request(request, &mut wire).expect("encode request");
        wire
    }

    /// Receives one reply frame.
    pub fn recv(&mut self) -> Reply {
        let mut buf = [0_u8; 8192];
        loop {
            if let Some(frame) = self.decoder.next_frame().expect("frame decode") {
                return decode_reply(&frame)
                    .expect("reply decode")
                    .expect("known reply");
            }
            let n = self.sock.read(&mut buf).expect("read socket");
            assert!(n > 0, "daemon closed the connection");
            self.decoder.push(&buf[..n]);
        }
    }

    /// Sends a request and returns the next non-`Entry` reply.
    pub fn call(&mut self, request: &Request) -> Reply {
        self.send(request);
        loop {
            match self.recv() {
                Reply::Entry { .. } => continue,
                reply => return reply,
            }
        }
    }

    /// Asserts the daemon closes this connection without another reply.
    pub fn expect_eof(&mut self) {
        let mut buf = [0_u8; 64];
        loop {
            match self.sock.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => self.decoder.push(&buf[..n]),
                Err(error) => panic!("expected EOF, got {error}"),
            }
            assert!(
                self.decoder.next_frame().expect("frame decode").is_none(),
                "unexpected reply before EOF"
            );
        }
    }

    /// Sends `Hello{version: 1, features: 0}` and checks the reply.
    pub fn hello(&mut self) {
        let reply = self.call(&Request::Hello {
            version: 1,
            features: 0,
        });
        assert_eq!(
            reply,
            Reply::Hello {
                version: 1,
                features: 0
            },
            "unexpected hello"
        );
    }

    /// Sends an `Open` request for `journal` with the minimum budget.
    pub fn open_min(&mut self, journal: JournalId) -> Reply {
        self.call(&Request::Open {
            journal,
            meta: b"meta".to_vec(),
            budget: PROC_MIN_JOURNAL_BUDGET,
        })
    }

    /// Sends `Spawn` for one shell command.
    pub fn spawn_shell(
        &mut self,
        journal: JournalId,
        proc_id: u64,
        epoch: u64,
        argv: &[&str],
        env: &[&str],
        cwd: &str,
        cols: u16,
        rows: u16,
    ) -> Reply {
        let spec = spawn_spec(journal, proc_id, epoch, argv, env, cwd, cols, rows);
        self.call(&Request::Spawn(spec))
    }
}

/// Builds a `SpawnSpec` with template name `shell`.
pub fn spawn_spec(
    journal: JournalId,
    proc_id: u64,
    epoch: u64,
    argv: &[&str],
    env: &[&str],
    cwd: &str,
    cols: u16,
    rows: u16,
) -> SpawnSpec {
    SpawnSpec::try_new(
        journal,
        "shell".to_owned(),
        argv.iter().map(|arg| (*arg).to_owned()).collect(),
        env.iter().map(|entry| (*entry).to_owned()).collect(),
        cwd.to_owned(),
        cols,
        rows,
        ProcId::try_new(proc_id).expect("nonzero proc"),
        Epoch::try_new(epoch).expect("nonzero epoch"),
    )
    .expect("valid spawn spec")
}

/// A journal id from one repeated byte.
pub fn jid(byte: u8) -> JournalId {
    JournalId::from_bytes([byte; 16])
}

/// Sends `Subscribe` and reads `Entry` records until the first `Exit`,
/// returning all entries including the exit response and its status.
pub fn entries_until_exit(conn: &mut Conn) -> (Vec<Reply>, ExitStatus) {
    let mut entries = Vec::new();
    loop {
        let reply = conn.recv();
        match reply {
            Reply::Entry {
                kind: lattice_proc_ipc::EntryKind::Exit { status },
                ..
            } => {
                entries.push(reply);
                return (entries, status);
            }
            Reply::Entry { .. } => entries.push(reply),
            other => panic!("unexpected reply while reading entries: {other:?}"),
        }
    }
}

/// Concatenates output bytes from entry replies.
pub fn output_bytes(entries: &[Reply]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for reply in entries {
        if let Reply::Entry {
            kind: lattice_proc_ipc::EntryKind::Output { bytes: chunk },
            ..
        } = reply
        {
            bytes.extend_from_slice(chunk);
        }
    }
    bytes
}

/// Connects to `socket` within [`TIMEOUT`], waiting for the daemon to listen.
pub fn connect_ready(socket: &Path) -> Conn {
    let deadline = Instant::now() + TIMEOUT;
    let stream = loop {
        match UnixStream::connect(socket) {
            Ok(stream) => break stream,
            Err(error) => {
                assert!(
                    Instant::now() < deadline,
                    "daemon did not listen on {}: {error}",
                    socket.display()
                );
                thread::sleep(Duration::from_millis(5));
            }
        }
    };
    Conn::new(stream)
}

/// Starts the daemon with `--data-dir <root>/data serve --socket <root>/proc.sock`
/// under the test env markers and connects a `Hello`-completed client.
pub fn start_standard() -> (tempfile::TempDir, Daemon, Conn) {
    let root = tempfile::tempdir().expect("tempdir");
    let data_dir = root.path().join("data");
    let socket = root.path().join("proc.sock");
    let args = os_args(&[
        "--data-dir",
        data_dir.to_str().expect("utf8 path"),
        "serve",
        "--socket",
        socket.to_str().expect("utf8 path"),
    ]);
    let envs = [
        ("LATTICE_DAEMON_LEAK", "1"),
        ("LATTICE_PARENT_CHECK", "leak"),
        ("INHERITED_MARKER", "from-daemon"),
    ];
    let child = command(&args, &envs, &["XDG_RUNTIME_DIR"])
        .spawn()
        .expect("spawn daemon");
    let mut conn = connect_ready(&socket);
    conn.hello();
    (root, Daemon { child, socket }, conn)
}

/// Starts the daemon on `args` and connects a `Hello`-completed client.
pub fn start_with(
    args: &[OsString],
    envs: &[(&str, &str)],
    removes: &[&str],
    socket: &Path,
) -> (Daemon, Conn) {
    let child = command(args, envs, removes).spawn().expect("spawn daemon");
    let mut conn = connect_ready(socket);
    conn.hello();
    (
        Daemon {
            child,
            socket: socket.to_path_buf(),
        },
        conn,
    )
}

/// Sends a `Subscribe` request without reading its stream.
pub fn send_subscribe(conn: &mut Conn, journal: JournalId, from_off: u64) {
    conn.send(&Request::Subscribe {
        journal,
        from_off: Offset::new(from_off),
    });
}

/// Reads `Entry` replies until the concatenated output contains `needle`.
pub fn entries_until_output(conn: &mut Conn, needle: &[u8]) -> Vec<Reply> {
    let mut entries = Vec::new();
    let mut out = Vec::new();
    while !out.windows(needle.len()).any(|window| window == needle) {
        let reply = conn.recv();
        match &reply {
            Reply::Entry { kind, .. } => {
                match kind {
                    lattice_proc_ipc::EntryKind::Output { bytes } => {
                        out.extend_from_slice(bytes);
                    }
                    lattice_proc_ipc::EntryKind::Exit { .. } => {
                        panic!("process exited before output {needle:?}")
                    }
                    lattice_proc_ipc::EntryKind::Resize { .. } => {}
                }
                entries.push(reply);
            }
            other => panic!("unexpected reply while reading output: {other:?}"),
        }
    }
    entries
}

/// Sends `Input` and reads until both its `InputAck` and `needle` output arrive,
/// returning every `Entry` reply seen.
pub fn input_ack_and_output(
    conn: &mut Conn,
    journal: JournalId,
    proc_id: u64,
    epoch: u64,
    bytes: Vec<u8>,
    needle: &[u8],
) -> Vec<Reply> {
    conn.send(&Request::Input {
        journal,
        proc: ProcId::try_new(proc_id).expect("nonzero proc"),
        epoch: Epoch::try_new(epoch).expect("nonzero epoch"),
        bytes,
    });
    let mut entries = Vec::new();
    let mut out = Vec::new();
    let mut acked = false;
    while !acked || !out.windows(needle.len()).any(|window| window == needle) {
        let reply = conn.recv();
        match &reply {
            Reply::InputAck {
                proc,
                epoch: ack_epoch,
                ..
            } => {
                assert_eq!(proc.raw(), proc_id, "InputAck proc");
                assert_eq!(ack_epoch.raw(), epoch, "InputAck epoch");
                acked = true;
            }
            Reply::Entry { kind, .. } => {
                match kind {
                    lattice_proc_ipc::EntryKind::Output { bytes } => {
                        out.extend_from_slice(bytes);
                    }
                    lattice_proc_ipc::EntryKind::Exit { .. } => {
                        panic!("process exited before output {needle:?}")
                    }
                    lattice_proc_ipc::EntryKind::Resize { .. } => {}
                }
                entries.push(reply);
            }
            other => panic!("unexpected reply for Input: {other:?}"),
        }
    }
    entries
}

/// Kills and reaps every process of `journal`, waits until drained, and drops it.
pub fn finish_journal(conn: &mut Conn, journal: JournalId) {
    let closed = conn.call(&Request::Close {
        journal,
        mode: lattice_proc_ipc::CloseMode::Kill,
    });
    assert_eq!(closed, Reply::Closed { journal }, "case=close kill");
    let waited = conn.call(&Request::Wait { journal });
    assert_eq!(waited, Reply::Waited { journal }, "case=wait");
    let dropped = conn.call(&Request::Drop { journal });
    assert_eq!(dropped, Reply::Dropped { journal }, "case=drop");
}
