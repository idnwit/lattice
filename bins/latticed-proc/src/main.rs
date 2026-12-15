#![doc = include_str!("../README.md")]
// The binary's contract is its stdout `--version` line (IU-13).
#![allow(clippy::print_stdout)]

mod args;
mod clients;
mod descendants;
mod dispatch;
mod error;
mod fanout;
mod limits;
mod live;
mod paths;
mod server;
mod start;

use args::Invocation;
use error::DaemonError;
use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    match args::parse(std::env::args_os()) {
        Ok(Invocation::Version) => {
            println!("latticed-proc {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Invocation::Serve(args)) => match start::run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => write_failure(&error),
        },
        Err(error) => write_failure(&error),
    }
}

/// Writes `<code>: <message>` and LF to stderr (LP-14, DCLI-19).
fn write_failure(error: &DaemonError) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    // Err: stderr is gone; the nonzero exit status still reports the failure.
    let _ignored = writeln!(stderr, "{}: {}", error.code(), error.message());
    ExitCode::FAILURE
}
