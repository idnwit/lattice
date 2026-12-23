//! The command line of RB-1 to RB-5: `--listen <socket-addr> [--log-dir <path>]
//! [--status <socket-addr>]`, `--help`, or `--version`.

use crate::error::RelayError;
use clap::{Parser, error::ErrorKind};
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;

/// What one invocation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invocation {
    /// Print help or version text to stdout and exit zero (IU-13).
    Display(String),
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
    /// TCP address of the status page; `None` opens no HTTP port (RB-24).
    pub(crate) status: Option<SocketAddr>,
}

/// The raw grammar. No config file, no data dir, and no environment variable (RB-5).
#[derive(Debug, Parser)]
#[command(
    name = "lattice-relay",
    version,
    about = "Serve the Lattice relay protocol on one UDP socket"
)]
struct Cli {
    /// IP-literal UDP socket address with a nonzero port (RB-1).
    #[arg(long, value_name = "socket-addr")]
    listen: SocketAddr,
    /// Log directory (RB-3); writes JSON lines to stdout when omitted (RB-4).
    #[arg(long, value_name = "path")]
    log_dir: Option<PathBuf>,
    /// IP-literal TCP address of the public status page (RB-24); no page when omitted.
    #[arg(long, value_name = "socket-addr")]
    status: Option<SocketAddr>,
}

/// Parses the process arguments, program name first. Every grammar or value error is
/// `relay.usage` (RB-14), except `--help` and `--version` which display and exit zero.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Invocation, RelayError> {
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
        Err(error) => return Err(RelayError::usage(first_line(&error))),
    };
    if cli.listen.port() == 0 {
        return Err(RelayError::usage("--listen must use a nonzero port"));
    }
    if cli.status.is_some_and(|status| status.port() == 0) {
        return Err(RelayError::usage("--status must use a nonzero port"));
    }
    if cli
        .log_dir
        .as_ref()
        .is_some_and(|dir| dir.as_os_str().is_empty())
    {
        return Err(RelayError::usage("--log-dir path must be nonempty"));
    }
    Ok(Invocation::Serve(ServeArgs {
        listen: cli.listen,
        log_dir: cli.log_dir,
        status: cli.status,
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
            status: None,
        });
        assert_eq!(got, Ok(want), "case=listen_and_log_dir");
        let got = parse_strs(&["--listen", "[::1]:7000", "--status", "0.0.0.0:7001"]);
        let want = Invocation::Serve(ServeArgs {
            listen: "[::1]:7000".parse().unwrap(),
            log_dir: None,
            status: Some("0.0.0.0:7001".parse().unwrap()),
        });
        assert_eq!(got, Ok(want), "case=ipv6_without_log_dir");
    }

    #[test]
    fn version_and_help_return_display_output() {
        let version = parse_strs(&["--version"]).expect("version");
        assert_eq!(
            version,
            Invocation::Display(format!("lattice-relay {}\n", env!("CARGO_PKG_VERSION"))),
            "case=iu_13"
        );
        let Invocation::Display(help) = parse_strs(&["--help"]).expect("help") else {
            panic!("case=help_variant");
        };
        assert!(help.contains("--listen"), "case=help_mentions_listen");
    }

    #[test]
    fn domain_validation_errors_are_relay_usage() {
        let cases: &[(&str, &[&str])] = &[
            ("rb_2_missing_listen", &[]),
            ("rb_1_dns_name", &["--listen", "localhost:7000"]),
            ("rb_1_no_port", &["--listen", "127.0.0.1"]),
            ("rb_1_zero_port", &["--listen", "127.0.0.1:0"]),
            (
                "status_zero_port",
                &["--listen", "127.0.0.1:7000", "--status", "127.0.0.1:0"],
            ),
            (
                "empty_log_dir",
                &["--listen", "127.0.0.1:7000", "--log-dir", ""],
            ),
        ];
        for (name, args) in cases {
            let error = parse_strs(args).expect_err(name);
            assert_eq!(error.code(), "relay.usage", "case={name}");
            assert!(!error.message().contains('\n'), "case={name}_one_line");
        }
    }
}
