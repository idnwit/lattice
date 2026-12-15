use std::io;

use rustix::process::WaitOptions;

/// How one child or adopted descendant ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildStatus {
    /// Exited with `code`.
    Exited(i32),
    /// Terminated by signal `signo`.
    Signaled(i32),
}

/// One `/proc` process matched by session id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionProcess {
    pid: u32,
    session: u32,
}

impl SessionProcess {
    /// The process id.
    pub fn pid(self) -> u32 {
        self.pid
    }

    /// The POSIX session id read from `/proc/<pid>/stat`.
    pub fn session(self) -> u32 {
        self.session
    }
}

/// Makes this process the Linux child subreaper so orphaned session
/// descendants are adopted for reaping (LP-37). A no-op off Linux, where the
/// adapter is deferred (LP-2).
///
/// # Errors
///
/// The `prctl(PR_SET_CHILD_SUBREAPER)` failure on Linux.
pub fn set_child_subreaper() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        rustix::process::set_child_subreaper(Some(rustix::process::getpid()))?;
    }
    Ok(())
}

/// Reaps at most one exited child or adopted descendant without blocking.
///
/// # Errors
///
/// Unexpected `waitpid(2)` failures. `ECHILD` (no children) is `Ok(None)`.
pub fn reap_any_nonblocking() -> io::Result<Option<(u32, ChildStatus)>> {
    loop {
        match rustix::process::wait(WaitOptions::NOHANG) {
            Ok(None) => return Ok(None),
            Ok(Some((pid, status))) => {
                let raw = pid.as_raw_nonzero().get();
                let pid = u32::try_from(raw)
                    .map_err(|_| io::Error::other("wait returned an invalid pid"))?;
                let status = match (status.exit_status(), status.terminating_signal()) {
                    (Some(code), _) => ChildStatus::Exited(code),
                    (None, Some(signal)) => ChildStatus::Signaled(signal),
                    // A status neither exited nor terminating is not a reap
                    // result we act on; keep draining.
                    (None, None) => continue,
                };
                return Ok(Some((pid, status)));
            }
            Err(rustix::io::Errno::CHILD) => return Ok(None),
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

/// Sends `signo` to process `pid` (LP-34).
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when `pid` is zero or `signo` is outside
/// `1..=64`, or any `kill(2)` failure.
pub fn signal_process(pid: u32, signo: i32) -> io::Result<()> {
    if pid == 0 || !(1..=64).contains(&signo) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid pid or signal",
        ));
    }
    crate::raw::kill_pid(pid, signo)
}

/// Sends `signo` to every process in group `pgid` (LP-44).
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when `pgid` is zero or `signo` is outside
/// `1..=64`, or any `kill(2)` failure.
pub fn signal_process_group(pgid: u32, signo: i32) -> io::Result<()> {
    if pgid == 0 || !(1..=64).contains(&signo) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid pgid or signal",
        ));
    }
    crate::raw::kill_pgroup(pgid, signo)
}

/// Lists live `/proc` processes whose session id is in `sessions`, sorted by
/// pid (LP-37, LP-44).
///
/// # Errors
///
/// Failure to read `/proc`; entries that vanish while scanned are skipped.
pub fn processes_in_sessions(sessions: &[u32]) -> io::Result<Vec<SessionProcess>> {
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let Ok(entry) = entry else { continue };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Some(session) = read_session(pid) else {
            continue;
        };
        if sessions.contains(&session) {
            found.push(SessionProcess { pid, session });
        }
    }
    found.sort_by_key(|process| process.pid);
    Ok(found)
}

/// Reads field 6 (session id) from `/proc/<pid>/stat`, tolerating a comm name
/// with spaces or parentheses by splitting after its last `)`.
fn read_session(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let close = stat.rfind(')')?;
    let rest = stat.get(close + 1..)?;
    let mut fields = rest.split_whitespace();
    fields.next()?; // state
    fields.next()?; // ppid
    fields.next()?; // pgrp
    fields.next()?.parse::<u32>().ok()
}
