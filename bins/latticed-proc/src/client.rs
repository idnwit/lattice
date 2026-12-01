//! `latticed-proc upgrade [--force]`: asks the running daemon to become this binary
//! (14-proc-state.md, rules 12, 13 and 19). Exit status: README › Usage.

use std::io::{self, Read as _, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use lattice_proc_ipc::{FEATURE_UPGRADE, FrameDecoder, PROTOCOL_VERSION, Reply, Request};

use crate::version;

/// The new image must answer `Hello` within this (rule 13).
const WAIT: Duration = Duration::from_secs(10);
/// Pause between connection attempts while the image switches.
const RETRY: Duration = Duration::from_millis(50);

/// One blocking connection: sends `req` after `Hello` and returns both answers.
fn call(path: &Path, timeout: Duration, req: Option<&Request>) -> io::Result<Vec<Reply>> {
    let mut sock = UnixStream::connect(path)?;
    sock.set_read_timeout(Some(timeout.max(RETRY)))?;
    let mut wire = Vec::new();
    let hello = Request::Hello {
        version: PROTOCOL_VERSION,
        features: FEATURE_UPGRADE,
    };
    for r in std::iter::once(&hello).chain(req) {
        lattice_proc_ipc::encode_request(r, &mut wire);
    }
    sock.write_all(&wire)?;
    let (mut dec, mut buf, mut got) = (FrameDecoder::new(), [0u8; 4096], Vec::new());
    while got.len() < 1 + usize::from(req.is_some()) {
        if let Some(frame) = dec.next_frame().map_err(io::Error::other)? {
            got.extend(lattice_proc_ipc::decode_reply(&frame).map_err(io::Error::other)?);
            continue;
        }
        match sock.read(&mut buf)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => dec.push(buf.get(..n).unwrap_or_default()),
        }
    }
    Ok(got)
}

/// The feature bits and version of a `Hello` reply.
fn hello(replies: &[Reply]) -> Option<(u64, Option<String>)> {
    let Some(Reply::Hello {
        features: f,
        proc_version: v,
        ..
    }) = replies.first()
    else {
        return None;
    };
    Some((*f, v.clone()))
}

/// Whether the running daemon stays: the whole build versions are equal and no `force`
/// (rule 12). A build of another commit differs in its `+<sha>`, so it upgrades.
fn stays(running: &str, ours: &str, force: bool) -> bool {
    !force && running == ours
}

/// Runs the upgrade; `force` upgrades even when the running version equals ours.
pub(crate) fn upgrade(force: bool) -> ExitCode {
    let ours = version();
    let sock = lattice_proc_ipc::default_socket_path(rustix::process::getuid().as_raw());
    let fail = |code: u8, why: String| {
        eprintln!("latticed-proc upgrade: {why}");
        ExitCode::from(code)
    };
    let (features, running) = match call(&sock, WAIT, None) {
        Ok(r) => hello(&r).unwrap_or_default(),
        Err(e) => return fail(3, format!("no daemon at {}: {e}", sock.display())),
    };
    let running = running.unwrap_or_else(|| "unknown, older".to_owned());
    if features & FEATURE_UPGRADE == 0 {
        return fail(2, format!("the daemon ({running}) cannot upgrade in place"));
    }
    if stays(&running, &ours, force) {
        println!("latticed-proc {ours} already runs");
        return ExitCode::SUCCESS;
    }
    let path = match std::env::current_exe() {
        Ok(exe) => exe.as_os_str().as_bytes().to_vec(),
        Err(e) => return fail(1, format!("own path: {e}")),
    };
    match call(&sock, WAIT, Some(&Request::Upgrade { path })).as_deref() {
        // The connection may end before `Upgrading` arrives: the new `Hello` decides.
        Ok([_, Reply::Upgrading]) | Err(_) => {}
        Ok([_, Reply::Error { msg, .. }]) => return fail(1, msg.clone()),
        Ok(other) => return fail(1, format!("unexpected {other:?}")),
    }
    let deadline = Instant::now() + WAIT;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let now = call(&sock, left, None).ok().and_then(|r| hello(&r)?.1);
        if now.as_deref() == Some(ours.as_str()) {
            println!("latticed-proc upgraded in place from {running} to {ours}");
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(RETRY);
    }
    let secs = WAIT.as_secs();
    fail(1, format!("no Hello from {ours} within {secs} s"))
}

#[cfg(test)]
mod tests {
    use super::stays;

    #[test]
    fn only_an_equal_build_version_stays_unless_forced() {
        let cases = [
            (
                "same build",
                "1.0.1+0123456789ab",
                "1.0.1+0123456789ab",
                false,
                true,
            ),
            (
                "other commit",
                "1.0.1+0123456789ab",
                "1.0.1+ba9876543210",
                false,
                false,
            ),
            (
                "local after ci",
                "1.0.1+0123456789ab",
                "1.0.1",
                false,
                false,
            ),
            ("other version", "1.0.0", "1.0.1", false, false),
            ("same local build", "1.0.1", "1.0.1", false, true),
            ("forced", "1.0.1", "1.0.1", true, false),
        ];
        for (name, running, ours, force, want) in cases {
            assert_eq!(stays(running, ours, force), want, "case={name}");
        }
    }
}
