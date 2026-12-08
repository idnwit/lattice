//! In-place upgrade (14-proc-state.md › Upgrade): `Upgrade{path}` in the old image,
//! `--resume` in the new one. Same pid, same children, same PTY masters.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lattice_proc_ipc::{ErrorCode, JournalId, Reply};
use lattice_proc_state::{Error, LAYOUT_VERSION, ProcState, Shm};
use rustix::io::FdFlags;

use crate::fanout::{ClientIdx, Fanout};
use crate::requests::{Answer, error};
use crate::server::{Live, Server, Slot, send};
use crate::sys;

/// `--check-layout` must exit within this (rule 14); polled every 10 ms.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// Each client gets this long to take its last replies before the switch (rule 15).
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// The installer keeps the replaced binary under this name beside the new one (rule 17).
const PREV: &str = "latticed-proc.prev";

impl Server {
    /// `Upgrade{path}`: checks the new binary, answers `Upgrading`, closes every client and
    /// `execve`s it (rules 14–15). Returns only when a check or `execve` fails.
    pub(crate) fn upgrade(&mut self, i: ClientIdx, path: &[u8]) -> Answer {
        let path = Path::new(OsStr::from_bytes(path));
        if !path.is_absolute() {
            return error(ErrorCode::Upgrade, "proc.upgrade: the path is not absolute");
        }
        if let Err(why) = check_layout(path) {
            return error(ErrorCode::Upgrade, &format!("proc.upgrade: {why}"));
        }
        self.reply(i, Some(Reply::Upgrading));
        self.close_clients();
        let why = self.exec(path);
        eprintln!("latticed-proc: execve: {why}; still the old image");
        crate::log::write(
            crate::log::Level::Error,
            module_path!(),
            &format!("execve {}: {why}; still the old image", path.display()),
        );
        if let Err(e) = self.set_cloexec(FdFlags::CLOEXEC) {
            eprintln!("latticed-proc: FD_CLOEXEC: {e}");
            crate::log::write(
                crate::log::Level::Error,
                module_path!(),
                &format!("FD_CLOEXEC: {e}"),
            );
        }
        None
    }

    /// Sends every client its queued replies in one write (up to [`CLOSE_TIMEOUT`]), then
    /// closes it.
    fn close_clients(&mut self) {
        for c in self.clients.drain(..).flatten() {
            let sock = &c.sock;
            let timeout = sock.set_write_timeout(Some(CLOSE_TIMEOUT));
            let sent = timeout
                .and_then(|()| sock.set_nonblocking(false))
                .and_then(|()| send(sock, &c.out));
            if let Err(e) = sent {
                eprintln!("latticed-proc: upgrade: a client lost its last replies: {e}");
                crate::log::write(
                    crate::log::Level::Warn,
                    module_path!(),
                    &format!("upgrade: a client lost its last replies: {e}"),
                );
            }
        }
        for s in self.journals.values_mut() {
            s.fanout = Fanout::default();
        }
    }

    /// Sets `flags` on the listener, every region fd and every PTY master.
    fn set_cloexec(&self, flags: FdFlags) -> io::Result<()> {
        rustix::io::fcntl_setfd(&self.listener, flags)?;
        for s in self.journals.values() {
            rustix::io::fcntl_setfd(s.state.storage().fd(), flags)?;
        }
        for master in self.live.values().filter_map(|p| p.master.as_ref()) {
            rustix::io::fcntl_setfd(master, flags)?;
        }
        Ok(())
    }

    /// `execve(path, ["latticed-proc", "--resume", listen, regions…])` with our env.
    /// Returns only on failure.
    fn exec(&self, path: &Path) -> io::Error {
        if let Err(e) = self.set_cloexec(FdFlags::empty()) {
            return e;
        }
        let fd = |f: RawFd| f.to_string();
        let regions = self.journals.values();
        Command::new(path)
            .arg0("latticed-proc")
            .arg("--resume")
            .arg(fd(self.listener.as_raw_fd()))
            .args(regions.map(|s| fd(s.state.storage().fd().as_raw_fd())))
            .exec()
    }
}

/// Runs `path --check-layout LAYOUT_VERSION` (rule 14).
fn check_layout(path: &Path) -> Result<(), String> {
    let layout = LAYOUT_VERSION.to_string();
    let child = Command::new(path)
        .args(["--check-layout", &layout])
        .stdin(Stdio::null())
        .spawn();
    let mut child = child.map_err(|e| format!("cannot run it: {}", e.kind()))?;
    let deadline = Instant::now() + CHECK_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => return Err(format!("--check-layout {LAYOUT_VERSION}: {st}")),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) | Err(_) => {
                // Best effort: a child that already ended needs neither.
                child.kill().ok();
                child.wait().ok();
                return Err(format!("--check-layout {LAYOUT_VERSION} timed out"));
            }
        }
    }
}

/// `--resume <listen fd> <region fd>…` in the new image (rule 16). Every check runs on
/// duplicate fds first, so a failure (its reason) leaves the inherited fds as they were.
pub(crate) fn resume(args: &[OsString]) -> Result<Server, String> {
    let fds = parse_fds(args)?;
    let (listen, regions) = fds.split_first().ok_or("no listen fd")?;
    let listener = sys::dup_inherited(*listen).map_err(|e| format!("listen fd: {e}"))?;
    let mut server = Server::serve(UnixListener::from(listener)).map_err(|e| e.to_string())?;
    let mut taken = fds.clone();
    taken.push(server.listener.as_raw_fd());
    let mut states: Vec<(JournalId, ProcState<Shm>)> = Vec::new();
    for raw in regions {
        let shm = sys::dup_inherited(*raw).and_then(Shm::open);
        let state = shm.map_err(Error::from).and_then(ProcState::resume);
        let state = state.map_err(|e| format!("region fd {raw}: {e}"))?;
        taken.push(state.storage().fd().as_raw_fd());
        let id = JournalId::try_new(state.id().to_vec()).map_err(|e| e.code().to_owned())?;
        if states.iter().any(|(other, _)| *other == id) {
            return Err(format!("region fd {raw}: a second region of its journal"));
        }
        states.push((id, state));
    }
    // Each master is adopted once: never stdio, an argument, a duplicate or another master.
    let live = states
        .iter()
        .flat_map(|(_, s)| s.procs())
        .filter(|p| p.exit().is_none());
    for master in live.filter_map(|p| p.master()) {
        if master <= 2 || taken.contains(&master) {
            return Err(format!("master fd {master} is not a PTY of its own"));
        }
        taken.push(master);
    }
    // Nothing fails from here on: close the originals, take over the masters.
    for raw in &fds {
        drop(sys::adopt_inherited(*raw));
    }
    for (id, state) in states {
        let slot = server.adopt_procs(&id, state);
        server.journals.insert(id, slot);
    }
    Ok(server)
}

impl Server {
    /// Rebuilds the fd and pid tables of one journal from its process records.
    fn adopt_procs(&mut self, journal: &JournalId, mut state: ProcState<Shm>) -> Slot {
        for p in state.procs() {
            self.next_proc = self.next_proc.max(p.id().saturating_add(1));
            if p.exit().is_some() {
                continue;
            }
            let master = p.master().and_then(|raw| sys::adopt_inherited(raw).ok());
            let master =
                master.filter(|m| rustix::io::fcntl_setfd(m.as_fd(), FdFlags::CLOEXEC).is_ok());
            if master.is_none() && p.master().is_some() {
                state.update_proc(&p.without_master());
            }
            self.live
                .insert(p.id(), Live::new(journal.clone(), p.pid(), master));
        }
        let fanout = Fanout::default();
        Slot { state, fanout }
    }
}

/// Fd numbers of `--resume`: each at least 3, no repeats.
fn parse_fds(args: &[OsString]) -> Result<Vec<RawFd>, String> {
    let mut fds: Vec<RawFd> = Vec::new();
    for a in args {
        let fd = a.to_str().and_then(|s| s.parse().ok());
        let fd = fd.filter(|fd| *fd > 2 && !fds.contains(fd));
        fds.push(fd.ok_or_else(|| format!("bad or repeated fd {}", a.to_string_lossy()))?);
    }
    Ok(fds)
}

/// Rule 17: `execve`s `latticed-proc.prev` beside this binary with the same arguments.
/// Returns only on failure; `.prev` itself never falls back again.
pub(crate) fn exec_prev(args: &[OsString]) -> io::Error {
    let exe = std::env::current_exe().unwrap_or_default();
    if exe.file_name().is_none_or(|name| name == PREV) {
        return io::Error::other("this is the previous binary, or no own path");
    }
    Command::new(exe.with_file_name(PREV))
        .arg0("latticed-proc")
        .arg("--resume")
        .args(args)
        .exec()
}
