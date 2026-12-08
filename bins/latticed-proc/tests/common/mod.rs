//! Shared harness: the real daemon binary on a temp socket, driven over `lattice-proc-ipc`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    dead_code,
    unreachable_pub,
    reason = "test harness helpers: a failure should abort the test; each test file uses a part"
)]

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use lattice_proc_ipc::{
    EntryKind, ExitStatus, FEATURE_UPGRADE, FrameDecoder, JournalId, OpenSpec, ProcId, Reply,
    Request, SOCKET_ENV, SpawnSpec, decode_reply, encode_request,
};

/// The daemon, killed when the test ends.
pub struct Daemon {
    pub child: Child,
    pub dir: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Best effort: the test is over either way.
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

pub struct Conn {
    pub sock: UnixStream,
    pub dec: FrameDecoder,
}

impl Conn {
    pub fn send(&mut self, req: &Request) {
        let mut wire = Vec::new();
        encode_request(req, &mut wire);
        self.sock.write_all(&wire).unwrap();
    }

    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.sock.write_all(bytes).unwrap();
    }

    pub fn recv(&mut self) -> Reply {
        let mut buf = [0u8; 4096];
        loop {
            if let Some(frame) = self.dec.next_frame().unwrap() {
                return decode_reply(&frame).unwrap().unwrap();
            }
            let n = self.sock.read(&mut buf).unwrap();
            assert!(n > 0, "daemon closed the connection");
            self.dec.push(&buf[..n]);
        }
    }

    /// Sends `req` and returns its reply. Output of a subscribed journal may still arrive
    /// first (a tty echo, then the child's own output), so `Entry` pushes are skipped.
    pub fn call(&mut self, req: &Request) -> Reply {
        self.send(req);
        loop {
            match self.recv() {
                Reply::Entry { .. } => continue,
                reply => return reply,
            }
        }
    }

    /// Reads entries of `journal` until an `Exit`; returns all `Out` bytes and the status.
    pub fn until_exit(&mut self) -> (Vec<u8>, ExitStatus) {
        let mut out = Vec::new();
        loop {
            match self.recv() {
                Reply::Entry {
                    entry: EntryKind::Out { bytes, .. },
                    ..
                } => out.extend(bytes),
                Reply::Entry {
                    entry: EntryKind::Exit { status, .. },
                    ..
                } => return (out, status),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    /// Reads `Out` entries until `needle` shows up.
    pub fn until_output(&mut self, needle: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        while !out.windows(needle.len()).any(|w| w == needle) {
            match self.recv() {
                Reply::Entry {
                    entry: EntryKind::Out { bytes, .. },
                    ..
                } => out.extend(bytes),
                other => panic!("unexpected {other:?}"),
            }
        }
        out
    }
}

pub fn start(name: &str) -> (Daemon, Conn) {
    let dir = std::env::temp_dir().join(format!("lp-{}-{name}", std::process::id()));
    let sock = dir.join("proc.sock");
    let child = Command::new(env!("CARGO_BIN_EXE_latticed-proc"))
        .env(SOCKET_ENV, &sock)
        // The daemon's file log (spec 12) goes to the test dir, never to the user's data dir.
        .env("LATTICE_DATA_DIR", &dir)
        .spawn()
        .unwrap();
    let daemon = Daemon { child, dir };
    let deadline = Instant::now() + Duration::from_secs(10);
    let sock = loop {
        match UnixStream::connect(&sock) {
            Ok(s) => break s,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("daemon did not listen: {e}"),
        }
    };
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut conn = Conn {
        sock,
        dec: FrameDecoder::new(),
    };
    let hello = conn.call(&Request::Hello {
        version: 1,
        features: 0,
    });
    assert_eq!(
        hello,
        Reply::Hello {
            version: 1,
            features: FEATURE_UPGRADE,
            proc_version: Some(build_version()),
        }
    );
    (daemon, conn)
}

/// The daemon's build version, as rule 20 defines it: the crate version, then `+` and
/// `LATTICE_BUILD_SHA` when the build had it (14-proc-state.md).
pub fn build_version() -> String {
    let pkg = env!("CARGO_PKG_VERSION");
    option_env!("LATTICE_BUILD_SHA").map_or_else(|| pkg.to_owned(), |sha| [pkg, sha].join("+"))
}

/// A new connection to the daemon in `dir`, `Hello` done; waits while an image switches.
pub fn connect(dir: &std::path::Path) -> Conn {
    let deadline = Instant::now() + Duration::from_secs(10);
    let sock = loop {
        match UnixStream::connect(dir.join("proc.sock")) {
            Ok(s) => break s,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("daemon did not listen: {e}"),
        }
    };
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut conn = Conn {
        sock,
        dec: FrameDecoder::new(),
    };
    let hello = conn.call(&Request::Hello {
        version: 1,
        features: FEATURE_UPGRADE,
    });
    assert!(matches!(hello, Reply::Hello { .. }), "{hello:?}");
    conn
}

pub fn jid(n: u64) -> JournalId {
    JournalId::try_new(n.to_be_bytes().to_vec()).unwrap()
}

pub fn open_and_spawn(conn: &mut Conn, j: &JournalId, argv: &[&str]) -> ProcId {
    let open = OpenSpec::try_new(j.clone(), b"meta".to_vec(), 16 << 20).unwrap();
    assert_eq!(
        conn.call(&Request::Open(open)),
        Reply::Opened { journal: j.clone() }
    );
    let argv = argv.iter().map(|a| a.as_bytes().to_vec()).collect();
    let spec = SpawnSpec::try_new(j.clone(), argv, Vec::new(), 80, 24)
        .unwrap()
        .with_env(b"LATTICE_TEST".to_vec(), b"1".to_vec())
        .unwrap();
    let Reply::Spawned { id, pid } = conn.call(&Request::Spawn(spec)) else {
        panic!("spawn failed");
    };
    assert!(pid > 0);
    id
}
