use crate::error::DaemonError;
use clap::{Parser, Subcommand};
use std::ffi::OsString;
use std::path::PathBuf;

/// What one invocation asks for (LP-7 to LP-9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    /// Print `latticed-proc <build version>` and exit zero (IU-13).
    Version,
    /// Serve the process daemon.
    Serve(ServeArgs),
}

/// Validated `serve` arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServeArgs {
    /// Global `--data-dir`, highest in PAIR-15 precedence.
    pub(crate) data_dir: Option<PathBuf>,
    /// Absolute socket override (LP-8).
    pub(crate) socket: Option<PathBuf>,
}

/// The raw grammar: `latticed-proc [--data-dir <path>] serve [--socket <path>]`
/// or `latticed-proc --version`. No `upgrade` and no `--resume` (LP-9).
#[derive(Debug, Parser)]
#[command(
    name = "latticed-proc",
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
    /// Serve the process daemon until a stop signal or a fatal failure.
    #[command(disable_help_flag = true)]
    Serve {
        #[arg(long, value_name = "path")]
        socket: Option<PathBuf>,
    },
}

/// Parses the process arguments, program name first. Every grammar or value
/// error is `proc.usage` (LP-14).
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Invocation, DaemonError> {
    let cli = Cli::try_parse_from(args).map_err(|error| DaemonError::usage(first_line(&error)))?;
    if cli.version {
        return match cli.command {
            None => Ok(Invocation::Version),
            Some(_) => Err(DaemonError::usage("--version takes no command")),
        };
    }
    let Some(Command::Serve { socket }) = cli.command else {
        return Err(DaemonError::usage("a command is required: serve"));
    };
    if cli
        .data_dir
        .as_ref()
        .is_some_and(|dir| dir.as_os_str().is_empty())
    {
        return Err(DaemonError::usage("--data-dir path must be nonempty"));
    }
    if let Some(socket) = &socket
        && !socket.is_absolute()
    {
        return Err(DaemonError::usage("--socket must be an absolute path"));
    }
    Ok(Invocation::Serve(ServeArgs {
        data_dir: cli.data_dir,
        socket,
    }))
}

/// Clap's first rendered line without its `error: ` prefix, so the exit line
/// stays one line.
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
            std::iter::once("latticed-proc")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    #[test]
    fn serve_takes_data_dir_before_the_command_and_an_absolute_socket() {
        let parsed = parse_strs(&["--data-dir", "/d", "serve", "--socket", "/r/proc.sock"]);
        let want = ServeArgs {
            data_dir: Some(PathBuf::from("/d")),
            socket: Some(PathBuf::from("/r/proc.sock")),
        };
        assert_eq!(parsed, Ok(Invocation::Serve(want)), "case=serve");
    }

    #[test]
    fn version_is_exclusive() {
        assert_eq!(
            parse_strs(&["--version"]),
            Ok(Invocation::Version),
            "case=alone"
        );
        assert_eq!(
            parse_strs(&["--version", "serve"]).map_err(|e| e.code()),
            Err("proc.usage"),
            "case=with_command"
        );
    }

    #[test]
    fn grammar_and_value_errors_are_proc_usage() {
        let cases: &[(&str, &[&str])] = &[
            ("no_command", &[]),
            ("upgrade", &["upgrade"]),
            ("resume", &["--resume"]),
            ("relative_socket", &["serve", "--socket", "proc.sock"]),
            ("empty_data_dir", &["--data-dir", "", "serve"]),
            ("data_dir_after_serve", &["serve", "--data-dir", "/d"]),
            ("extra_arg", &["serve", "extra"]),
        ];
        for (name, args) in cases {
            assert_eq!(
                parse_strs(args).map_err(|e| e.code()),
                Err("proc.usage"),
                "case={name}"
            );
        }
    }
}
