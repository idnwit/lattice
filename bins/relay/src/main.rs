#![doc = include_str!("../README.md")]
// The binary's contract is its stdout `--version` line (IU-13).
#![allow(clippy::print_stdout)]

mod args;
mod bounds;
mod error;
mod serve;

use args::Invocation;
use error::RelayError;
use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    match args::parse(std::env::args_os()) {
        Ok(Invocation::Version) => {
            println!("lattice-relay {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Invocation::Serve(args)) => match serve::run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => write_failure(&error),
        },
        Err(error) => write_failure(&error),
    }
}

/// Writes `<code>: <message>` and LF to stderr (RB-14, DCLI-19).
fn write_failure(error: &RelayError) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    // Err: stderr is gone; the nonzero exit status still reports the failure.
    let _ignored = writeln!(stderr, "{}: {}", error.code(), error.message());
    ExitCode::FAILURE
}
