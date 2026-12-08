#![doc = include_str!("../README.md")]
#![allow(
    clippy::print_stdout,
    reason = "binary: --version and upgrade print to stdout"
)]

mod client;
mod fanout;
mod log;
mod procs;
mod pty;
mod requests;
mod server;
#[allow(
    unsafe_code,
    reason = "pre_exec for the PTY, and taking over fds inherited through execve"
)]
mod sys;
mod upgrade;

use std::ffi::OsString;
use std::process::ExitCode;

/// This binary's build version: `--version`, `proc_version` in `Hello`, and what `upgrade`
/// compares (14-proc-state.md, rules 11, 12 and 20; D62).
pub(crate) fn version() -> String {
    build_version(env!("CARGO_PKG_VERSION"), option_env!("LATTICE_BUILD_SHA"))
}

/// `X.Y.Z+<sha>` when CI set `LATTICE_BUILD_SHA` (12 hex digits of the commit), else `X.Y.Z`.
fn build_version(pkg: &str, sha: Option<&str>) -> String {
    match sha {
        Some(sha) => format!("{pkg}+{sha}"),
        None => pkg.to_owned(),
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    match (args.first().and_then(|a| a.to_str()), rest) {
        (None, _) => start(None),
        (Some("--version"), []) => {
            println!("latticed-proc {}", version());
            ExitCode::SUCCESS
        }
        // Exit 0 when this binary reads region layout `N` (rule 14).
        (Some("--check-layout"), [n]) => match n.to_str().map(str::parse::<u16>) {
            Some(Ok(lattice_proc_state::LAYOUT_VERSION)) => ExitCode::SUCCESS,
            _ => ExitCode::FAILURE,
        },
        (Some("upgrade"), []) => client::upgrade(false),
        (Some("upgrade"), [f]) if f == "--force" => client::upgrade(true),
        (Some("--resume"), _) => start(Some(rest)),
        _ => {
            eprintln!("usage: latticed-proc [--version | --check-layout N | upgrade [--force]]");
            ExitCode::from(2)
        }
    }
}

/// Serves on a new socket, or with `--resume` args in the image after an upgrade; then
/// `latticed-proc.prev` when a region fails its check (rules 16–17).
fn start(resume: Option<&[OsString]>) -> ExitCode {
    log::write(
        log::Level::Info,
        module_path!(),
        &format!("start version={}", version()),
    );
    // Linux: the child subreaper. It survives `execve`; setting it again is harmless.
    #[cfg(target_os = "linux")]
    if let Err(e) = rustix::process::set_child_subreaper(Some(rustix::process::getpid())) {
        eprintln!("latticed-proc: PR_SET_CHILD_SUBREAPER: {e}");
        log::write(
            log::Level::Error,
            module_path!(),
            &format!("PR_SET_CHILD_SUBREAPER: {e}"),
        );
        return ExitCode::FAILURE;
    }
    let server = match resume {
        None => {
            let path = lattice_proc_ipc::default_socket_path(rustix::process::getuid().as_raw());
            server::Server::bind(&path).map_err(|e| format!("bind {}: {e}", path.display()))
        }
        Some(args) => upgrade::resume(args).map_err(|why| {
            eprintln!("latticed-proc: resume: {why}; trying latticed-proc.prev");
            log::write(
                log::Level::Warn,
                module_path!(),
                &format!("resume: {why}; trying latticed-proc.prev"),
            );
            format!("latticed-proc.prev: {}", upgrade::exec_prev(args))
        }),
    };
    match server.map(|s| s.run().map_err(|e| format!("poll: {e}"))) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(why)) | Err(why) => {
            eprintln!("latticed-proc: {why}");
            log::write(log::Level::Error, module_path!(), &why);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::build_version;

    #[test]
    fn a_ci_build_appends_the_commit_to_its_version() {
        let cases = [
            ("ci", Some("0123456789ab"), "1.0.1+0123456789ab"),
            ("local", None, "1.0.1"),
        ];
        for (name, sha, want) in cases {
            assert_eq!(build_version("1.0.1", sha), want, "case={name}");
        }
    }
}
