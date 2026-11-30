#![doc = include_str!("../README.md")]

mod fanout;
mod journal;
mod pty;
mod requests;
mod server;

use std::process::ExitCode;

fn main() -> ExitCode {
    let path = lattice_proc_ipc::default_socket_path(rustix::process::getuid().as_raw());
    #[cfg(target_os = "linux")]
    if let Err(e) = rustix::process::set_child_subreaper(Some(rustix::process::getpid())) {
        eprintln!("latticed-proc: PR_SET_CHILD_SUBREAPER: {e}");
        return ExitCode::FAILURE;
    }
    let server = match server::Server::bind(&path) {
        Ok(server) => server,
        Err(e) => {
            eprintln!("latticed-proc: bind {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    match server.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("latticed-proc: poll: {e}");
            ExitCode::FAILURE
        }
    }
}
