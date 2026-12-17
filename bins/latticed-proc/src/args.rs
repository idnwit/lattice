use crate::error::DaemonError;
use clap::{Parser, Subcommand, error::ErrorKind};
use std::ffi::OsString;
use std::path::PathBuf;

/// What one invocation asks for (LP-7 to LP-9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    /// Print help or version text to stdout and exit zero (IU-13).
    Display(String),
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

/// The raw grammar: `latticed-proc [--data-dir <path>] serve [--socket <path>]`,
/// `--help`, or `--version`. No `upgrade` and no `--resume` (LP-9).
#[derive(Debug, Parser)]
#[command(
    name = "latticed-proc",
    version,
    about = "Serve the Lattice worker process daemon"
)]
struct Cli {
    /// Data directory (PAIR-15); defaults to `$LATTICE_DATA_DIR`, then the platform path.
    #[arg(long, value_name = "path")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the process daemon until a stop signal or a fatal failure.
    Serve {
        /// Absolute Unix socket path overriding `<runtime_dir>/proc.sock` (LP-8).
        #[arg(long, value_name = "path")]
        socket: Option<PathBuf>,
    },
}

/// Parses the process arguments, program name first. Every grammar or value
/// error is `proc.usage` (LP-14), except `--help` and `--version` which
/// display and exit zero.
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
    let Command::Serve { socket } = cli.command;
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
    fn version_and_help_return_display_output() {
        assert_eq!(
            parse_strs(&["--version"]),
            Ok(Invocation::Display(format!(
                "latticed-proc {}\n",
                env!("CARGO_PKG_VERSION")
            ))),
            "case=iu_13"
        );
        let Invocation::Display(help) = parse_strs(&["--help"]).expect("help") else {
            panic!("case=help_variant");
        };
        assert!(help.contains("serve"), "case=help_mentions_serve");
        let Invocation::Display(sub_help) = parse_strs(&["serve", "--help"]).expect("sub_help")
        else {
            panic!("case=sub_help_variant");
        };
        assert!(
            sub_help.contains("--socket"),
            "case=sub_help_mentions_socket"
        );
    }

    #[test]
    fn domain_validation_errors_are_proc_usage() {
        let cases: &[(&str, &[&str])] = &[
            ("no_command", &[]),
            ("upgrade", &["upgrade"]),
            ("resume", &["--resume"]),
            ("relative_socket", &["serve", "--socket", "proc.sock"]),
            ("empty_data_dir", &["--data-dir", "", "serve"]),
        ];
        for (name, args) in cases {
            let error = parse_strs(args).expect_err(name);
            assert_eq!(error.code(), "proc.usage", "case={name}");
            assert!(!error.message().contains('\n'), "case={name}_one_line");
        }
    }
}
