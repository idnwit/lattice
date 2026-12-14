//! The command line of `docs/specs/operations/06-deck.md` DK-1 to DK-5 and
//! DK-21: every argument or value error is `deck.usage` (DK-10).

use std::ffi::OsString;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use clap::Parser;
use lattice_link_contract::NodeId;

use crate::error::DeckError;

/// Wildcard IPv4 bind with an ephemeral port: the deck only dials.
pub(crate) const ANY_BIND: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

/// GPUI deck arguments.
#[derive(Debug, Parser)]
#[command(
    name = "lattice-deck",
    about = "Run the Lattice deck against its paired worker",
    disable_help_flag = true,
    disable_version_flag = true
)]
pub(crate) struct Args {
    /// Exact data directory holding `config.toml` and the identity key
    /// (PAIR-15); defaults to `$LATTICE_DATA_DIR`, then the platform path.
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
    /// UDP endpoint the deck node binds.
    #[arg(long, default_value_t = ANY_BIND)]
    pub(crate) bind: SocketAddr,
    /// Relay endpoint overriding `[relay] addr` of `config.toml` (PAIR-36);
    /// with neither, the node reaches the worker over direct chains only.
    #[arg(long)]
    pub(crate) relay: Option<SocketAddr>,
    /// Initially active pinned worker peer id; every pinned worker is bound
    /// regardless, and the first pinned worker is active by default.
    #[arg(long)]
    pub(crate) worker: Option<NodeId>,
    /// Initial window width in points.
    #[arg(long, default_value_t = 1280.0)]
    pub(crate) width: f32,
    /// Initial window height in points.
    #[arg(long, default_value_t = 800.0)]
    pub(crate) height: f32,
}

/// Parses the process arguments, program name first. Every grammar or value
/// error is `deck.usage` (DK-10).
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, DeckError> {
    let args = Args::try_parse_from(args).map_err(|error| DeckError::usage(first_line(&error)))?;
    if args
        .data_dir
        .as_ref()
        .is_some_and(|dir| dir.as_os_str().is_empty())
    {
        return Err(DeckError::usage("--data-dir path must be nonempty"));
    }
    Ok(args)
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

    fn parse_strs(args: &[&str]) -> Result<Args, DeckError> {
        parse(
            std::iter::once("lattice-deck")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    #[test]
    fn defaults_and_explicit_values_parse() {
        let defaults = parse_strs(&[]).expect("defaults");
        assert_eq!(defaults.bind, ANY_BIND, "case=bind-default");
        assert_eq!(defaults.width, 1280.0, "case=width-default");
        assert_eq!(defaults.height, 800.0, "case=height-default");
        assert!(defaults.data_dir.is_none(), "case=data-dir-default");

        let explicit = parse_strs(&[
            "--data-dir",
            "/d",
            "--bind",
            "127.0.0.1:9000",
            "--relay",
            "127.0.0.1:7000",
            "--worker",
            &NodeId::from_bytes([2; 32]).to_hex(),
            "--width",
            "800",
            "--height",
            "600",
        ])
        .expect("explicit values");
        assert_eq!(explicit.data_dir, Some(PathBuf::from("/d")));
        assert_eq!(explicit.width, 800.0, "case=width");
        assert_eq!(explicit.height, 600.0, "case=height");
    }

    #[test]
    fn grammar_and_value_errors_are_deck_usage() {
        let cases: &[(&str, &[&str])] = &[
            ("unknown_flag", &["--nope"]),
            ("missing_value", &["--bind"]),
            ("bad_bind", &["--bind", "not-an-addr"]),
            ("bad_width", &["--width", "wide"]),
            ("bad_height", &["--height", "tall"]),
            ("malformed_worker", &["--worker", "not-hex"]),
            ("malformed_relay", &["--relay", "udp://127.0.0.1:7000"]),
            ("positional", &["extra"]),
            ("empty_data_dir", &["--data-dir", ""]),
            ("no_help_flag", &["--help"]),
            ("no_version_flag", &["--version"]),
        ];
        for (name, args) in cases {
            let error = parse_strs(args).expect_err(name);
            assert_eq!(error.code(), "deck.usage", "case={name}");
            assert!(!error.message().is_empty(), "case={name}_message");
            assert!(!error.message().contains('\n'), "case={name}_one_line");
        }
    }
}
