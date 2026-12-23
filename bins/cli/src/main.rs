#![doc = include_str!("../README.md")]

mod args;
mod error;
mod invite_cmd;
mod node_cmd;
mod output;
mod pairing_cmd;
mod probe;
mod relay_cmd;

use args::{Command, Invocation};
use error::CliError;
use output::Output;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args = parse_os_args();
    match args.and_then(|args| run(&args)) {
        Ok(output) => write_output(&output),
        Err(error) => write_failure(&error),
    }
}

fn parse_os_args() -> Result<Vec<String>, CliError> {
    std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| CliError::usage("arguments must be valid UTF-8"))
        })
        .collect()
}

/// Executes one parsed development CLI invocation.
///
/// The return value captures exact stdout/stderr bytes for short-lived
/// commands. `relay run` and `node run` do not return while healthy. Argument
/// grammar is strict: unknown, duplicate, missing, or extra arguments are
/// `cli.usage` before any filesystem or network effect.
fn run(argv: &[String]) -> Result<Output, CliError> {
    let parsed = match args::parse(argv)? {
        Invocation::Display(text) => return Ok(Output::with_stdout(text)),
        Invocation::Command(args) => args,
    };
    match parsed.command {
        Command::Init { role, chains, name } => {
            pairing_cmd::init(parsed.data_dir, role, chains, name)
        }
        Command::Pair { no_invite: false } => invite_cmd::run(parsed.data_dir),
        Command::Pair { no_invite: true } => pairing_cmd::pair(parsed.data_dir),
        Command::PairAdd { json } => pairing_cmd::pair_add(parsed.data_dir, &json),
        Command::SetRelay { addr } => pairing_cmd::set_relay(parsed.data_dir, addr.as_deref()),
        Command::RelayRun { listen } => relay_cmd::run(listen),
        Command::NodeRun { bind, relay } => node_cmd::run(parsed.data_dir, bind, relay),
        Command::NodeProbe { relay, peer, verb } => {
            probe::probe(parsed.data_dir, relay, peer, verb)
        }
    }
}

fn resolve_data_dir(explicit: Option<PathBuf>) -> Result<PathBuf, CliError> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    lattice_pairing::data_dir().ok_or_else(|| {
        CliError::config("no data directory could be resolved from the process environment")
    })
}

fn write_output(output: &Output) -> ExitCode {
    if write_all(std::io::stdout().lock(), output.stdout()).is_err() {
        return write_failure(&CliError::io("writing stdout failed"));
    }
    if write_all(std::io::stderr().lock(), output.stderr()).is_err() {
        return write_failure(&CliError::io("writing stderr failed"));
    }
    ExitCode::SUCCESS
}

fn write_all(mut writer: impl std::io::Write, output: &str) -> std::io::Result<()> {
    writer.write_all(output.as_bytes())?;
    writer.flush()
}

fn write_failure(error: &CliError) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    let _ignored = writeln!(stderr, "{}: {}", error.code(), error.message());
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::PROBE_TIMEOUT;

    #[test]
    fn explicit_data_dir_is_exact_and_not_canonicalized() {
        let exact = PathBuf::from("relative/../x");
        assert_eq!(
            resolve_data_dir(Some(exact.clone())).expect("explicit path"),
            exact,
            "case=exact"
        );
    }

    #[test]
    fn probe_timeout_is_documented_value() {
        assert_eq!(
            PROBE_TIMEOUT,
            std::time::Duration::from_secs(15),
            "case=timeout"
        );
    }

    #[test]
    fn missing_subcommand_is_usage_before_effects() {
        let error = run(&[]).expect_err("missing subcommand");
        assert_eq!(error.code(), "cli.usage", "case=usage");
    }
}
