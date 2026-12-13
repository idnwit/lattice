//! The command line of RB-1 to RB-5: `--listen <socket-addr> [--log-dir <path>]` or `--version`.

use crate::error::RelayError;
use clap::Parser;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;

/// What one invocation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    /// Print `lattice-relay <build version>` and exit zero (IU-13).
    Version,
    /// Serve the relay.
    Serve(ServeArgs),
}

/// Validated serve arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServeArgs {
    /// IP-literal UDP socket address with a nonzero port (RB-1).
    pub(crate) listen: SocketAddr,
    /// Explicit log directory (RB-3); `None` writes JSON lines to stdout (RB-4).
    pub(crate) log_dir: Option<PathBuf>,
}

/// The raw grammar. No help flag, no environment variable (RB-5).
#[derive(Debug, Parser)]
#[command(
    name = "lattice-relay",
    disable_help_flag = true,
    disable_version_flag = true
)]
struct Cli {
    #[arg(long, exclusive = true)]
    version: bool,
    #[arg(long, value_name = "socket-addr", required_unless_present = "version")]
    listen: Option<SocketAddr>,
    #[arg(long, value_name = "path")]
    log_dir: Option<PathBuf>,
}

/// Parses the process arguments, program name first. Every grammar or value error is
/// `relay.usage` (RB-14).
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Invocation, RelayError> {
    let cli = Cli::try_parse_from(args).map_err(|error| RelayError::usage(first_line(&error)))?;
    if cli.version {
        return Ok(Invocation::Version);
    }
    let listen = cli
        .listen
        .ok_or_else(|| RelayError::usage("--listen is required"))?;
    if listen.port() == 0 {
        return Err(RelayError::usage("--listen must use a nonzero port"));
    }
    if cli
        .log_dir
        .as_ref()
        .is_some_and(|dir| dir.as_os_str().is_empty())
    {
        return Err(RelayError::usage("--log-dir path must be nonempty"));
    }
    Ok(Invocation::Serve(ServeArgs {
        listen,
        log_dir: cli.log_dir,
    }))
}

/// Clap's first rendered line without its `error: ` prefix, so the exit line stays one line.
fn first_line(error: &clap::Error) -> String {
    let rendered = error.to_string();
    let line = rendered.lines().next().unwrap_or_default();
    line.strip_prefix("error: ").unwrap_or(line).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Invocation, RelayError> {
        parse(
            std::iter::once("lattice-relay")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    #[test]
    fn listen_and_log_dir_parse_exactly() {
        let got = parse_strs(&["--listen", "127.0.0.1:7000", "--log-dir", "/tmp/x"]);
        let want = Invocation::Serve(ServeArgs {
            listen: "127.0.0.1:7000".parse().unwrap(),
            log_dir: Some(PathBuf::from("/tmp/x")),
        });
        assert_eq!(got, Ok(want), "case=listen_and_log_dir");
        let got = parse_strs(&["--listen", "[::1]:7000"]);
        let want = Invocation::Serve(ServeArgs {
            listen: "[::1]:7000".parse().unwrap(),
            log_dir: None,
        });
        assert_eq!(got, Ok(want), "case=ipv6_without_log_dir");
    }

    #[test]
    fn version_alone_is_the_version_invocation() {
        assert_eq!(parse_strs(&["--version"]), Ok(Invocation::Version));
    }

    #[test]
    fn grammar_and_value_errors_are_relay_usage() {
        let cases: &[(&str, &[&str])] = &[
            ("rb_2_missing_listen", &[]),
            ("missing_value", &["--listen"]),
            ("rb_1_dns_name", &["--listen", "localhost:7000"]),
            ("rb_1_no_port", &["--listen", "127.0.0.1"]),
            ("rb_1_zero_port", &["--listen", "127.0.0.1:0"]),
            (
                "unknown_flag",
                &["--listen", "127.0.0.1:7000", "--config", "x"],
            ),
            ("positional", &["--listen", "127.0.0.1:7000", "extra"]),
            (
                "duplicate",
                &["--listen", "127.0.0.1:7000", "--listen", "127.0.0.1:7001"],
            ),
            (
                "empty_log_dir",
                &["--listen", "127.0.0.1:7000", "--log-dir", ""],
            ),
            (
                "version_with_listen",
                &["--version", "--listen", "127.0.0.1:7000"],
            ),
            ("no_help_flag", &["--help"]),
        ];
        for (name, args) in cases {
            let error = parse_strs(args).expect_err(name);
            assert_eq!(error.code(), "relay.usage", "case={name}");
            assert!(!error.message().contains('\n'), "case={name}_one_line");
        }
    }
}
