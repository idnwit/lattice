//! The command line of LD-1 to LD-4:
//! `latticed [--data-dir <path>] run --bind <socket-addr>` or `--version`.

use crate::error::DaemonError;
use clap::{Parser, Subcommand};
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;

/// What one invocation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    /// Print `latticed <build version>` and exit zero (IU-13).
    Version,
    /// Serve the worker.
    Run(RunArgs),
}

/// Validated `run` arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunArgs {
    /// The global `--data-dir`, highest in PAIR-15 precedence.
    pub(crate) data_dir: Option<PathBuf>,
    /// IP-literal UDP socket address with a nonzero port (LD-2, DCLI-1).
    pub(crate) bind: SocketAddr,
}

/// The raw grammar. No help flag and no `--relay` (LD-4).
#[derive(Debug, Parser)]
#[command(
    name = "latticed",
    disable_help_flag = true,
    disable_version_flag = true
)]
struct Cli {
    #[arg(long, exclusive = true)]
    version: bool,
    #[arg(long, value_name = "path")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
#[command(disable_help_subcommand = true)]
enum Command {
    /// Serve the worker until a stop signal or a fatal failure.
    #[command(disable_help_flag = true)]
    Run {
        #[arg(long, value_name = "socket-addr")]
        bind: SocketAddr,
    },
}

/// Parses the process arguments, program name first. Every grammar or
/// value error is `latticed.usage` (LD-16).
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Invocation, DaemonError> {
    let cli = Cli::try_parse_from(args).map_err(|error| DaemonError::usage(first_line(&error)))?;
    if cli.version {
        // `exclusive` covers flags only; a command beside it is an error too.
        return match cli.command {
            None => Ok(Invocation::Version),
            Some(_) => Err(DaemonError::usage("--version takes no command")),
        };
    }
    let Some(Command::Run { bind }) = cli.command else {
        return Err(DaemonError::usage("a command is required: run"));
    };
    if bind.port() == 0 {
        return Err(DaemonError::usage("--bind must use a nonzero port"));
    }
    if cli
        .data_dir
        .as_ref()
        .is_some_and(|dir| dir.as_os_str().is_empty())
    {
        return Err(DaemonError::usage("--data-dir path must be nonempty"));
    }
    Ok(Invocation::Run(RunArgs {
        data_dir: cli.data_dir,
        bind,
    }))
}

/// Clap's first rendered line without its `error: ` prefix, so the exit
/// line stays one line.
fn first_line(error: &clap::Error) -> String {
    let rendered = error.to_string();
    let line = rendered.lines().next().unwrap_or_default();
    line.strip_prefix("error: ").unwrap_or(line).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Invocation, DaemonError> {
        parse(
            std::iter::once("latticed")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    #[test]
    fn run_takes_the_data_dir_before_the_command() {
        let parsed = parse_strs(&["--data-dir", "/d", "run", "--bind", "127.0.0.1:9000"]);
        let want = RunArgs {
            data_dir: Some(PathBuf::from("/d")),
            bind: "127.0.0.1:9000".parse().expect("addr"),
        };
        assert_eq!(parsed, Ok(Invocation::Run(want)), "case=run");
    }

    #[test]
    fn version_is_exclusive() {
        assert_eq!(
            parse_strs(&["--version"]),
            Ok(Invocation::Version),
            "case=alone"
        );
        let mixed = parse_strs(&["--version", "run", "--bind", "127.0.0.1:9000"]);
        assert_eq!(
            mixed.map_err(|e| e.code()),
            Err("latticed.usage"),
            "case=mixed"
        );
    }
}
