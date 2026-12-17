//! The command line of LD-1 to LD-4:
//! `latticed [--data-dir <path>] run --bind <socket-addr>`, `--help`, or `--version`.

use crate::error::DaemonError;
use clap::{Parser, Subcommand, error::ErrorKind};
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;

/// What one invocation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    /// Print help or version text to stdout and exit zero (IU-13).
    Display(String),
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

/// The raw grammar. No `--relay` flag (LD-4).
#[derive(Debug, Parser)]
#[command(name = "latticed", version, about = "Serve the Lattice worker daemon")]
struct Cli {
    /// Data directory (PAIR-15); defaults to `$LATTICE_DATA_DIR`, then the platform path.
    #[arg(long, value_name = "path")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the worker until a stop signal or a fatal failure.
    Run {
        /// IP-literal UDP socket address with a nonzero port (LD-2, DCLI-1).
        #[arg(long, value_name = "socket-addr")]
        bind: SocketAddr,
    },
}

/// Parses the process arguments, program name first. Every grammar or
/// value error is `latticed.usage` (LD-16), except `--help` and `--version`
/// which display and exit zero.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Invocation, DaemonError> {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            return Ok(Invocation::Display(error.to_string()));
        }
        Err(error) => return Err(DaemonError::usage(first_line(&error))),
    };
    let Command::Run { bind } = cli.command;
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
    fn version_and_help_return_display_output() {
        assert_eq!(
            parse_strs(&["--version"]),
            Ok(Invocation::Display(format!(
                "latticed {}\n",
                env!("CARGO_PKG_VERSION")
            ))),
            "case=iu_13"
        );
        let Invocation::Display(help) = parse_strs(&["--help"]).expect("help") else {
            panic!("case=help_variant");
        };
        assert!(help.contains("run"), "case=help_mentions_run");
        let Invocation::Display(sub_help) = parse_strs(&["run", "--help"]).expect("sub_help")
        else {
            panic!("case=sub_help_variant");
        };
        assert!(sub_help.contains("--bind"), "case=sub_help_mentions_bind");
    }

    #[test]
    fn domain_validation_errors_are_latticed_usage() {
        for (name, args) in [
            ("zero_port", &["run", "--bind", "127.0.0.1:0"][..]),
            (
                "empty_data_dir",
                &["--data-dir", "", "run", "--bind", "127.0.0.1:9000"],
            ),
            ("no_command", &[]),
        ] {
            let error = parse_strs(args).expect_err(name);
            assert_eq!(error.code(), "latticed.usage", "case={name}");
            assert!(!error.message().contains('\n'), "case={name}_one_line");
        }
    }
}
