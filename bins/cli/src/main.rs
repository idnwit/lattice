#![doc = include_str!("../README.md")]
// Binaries may print (.rules/engineering.md, Lints).
#![allow(clippy::print_stdout)]

mod add_deck;
mod config;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};

/// Overrides the data dir (specs/01-pairing.md, Files).
const DATA_DIR_ENV: &str = "LATTICE_DATA_DIR";

/// `--version`: the build version (D62).
fn version() -> String {
    build_version(env!("CARGO_PKG_VERSION"), option_env!("LATTICE_BUILD_SHA"))
}

/// `X.Y.Z+<sha>` when CI set `LATTICE_BUILD_SHA` (12 hex digits of the commit), else `X.Y.Z`.
fn build_version(pkg: &str, sha: Option<&str>) -> String {
    match sha {
        Some(sha) => format!("{pkg}+{sha}"),
        None => pkg.to_owned(),
    }
}

/// Command-line arguments.
#[derive(Debug, Parser)]
#[command(version = version(), about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Pair this worker with a deck. Reads the invite code from stdin:
    /// `echo <code> | lattice add-deck`, or type it at the prompt.
    AddDeck {
        /// This worker's name, shown on the deck. Default: `name` in `config.toml`, else
        /// the host name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Show or change this worker's config (`config.toml`).
    Config {
        #[command(subcommand)]
        cmd: config::ConfigCmd,
    },
}

/// A failure prints one line, `error: <code>: <detail>`, and exits 1.
#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let cli = Cli::parse();
    match run(cli.cmd).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cmd: Cmd) -> anyhow::Result<()> {
    let dir = data_dir()?;
    match cmd {
        Cmd::AddDeck { name } => add_deck::run(name, &dir).await,
        Cmd::Config { cmd } => config::run(cmd, &dir).await,
    }
}

/// The data dir (specs/01-pairing.md, Files): `$LATTICE_DATA_DIR`, else the OS data dir.
/// `latticed` and the deck resolve the same dir.
fn data_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("no HOME")?;
    if cfg!(target_os = "macos") {
        return Ok(home.join("Library/Application Support/lattice"));
    }
    Ok(match std::env::var_os("XDG_DATA_HOME") {
        Some(xdg) => PathBuf::from(xdg).join("lattice"),
        None => home.join(".local/share/lattice"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ci_build_appends_the_commit_to_its_version() {
        let cases = [
            ("ci", Some("0123456789ab"), "0.1.0+0123456789ab"),
            ("local", None, "0.1.0"),
        ];
        for (name, sha, want) in cases {
            assert_eq!(build_version("0.1.0", sha), want, "case={name}");
        }
    }

    #[test]
    fn version_prints_the_build_version() {
        use clap::CommandFactory;
        let pkg = env!("CARGO_PKG_VERSION");
        let want = match option_env!("LATTICE_BUILD_SHA") {
            Some(sha) => [pkg, sha].join("+"),
            None => pkg.to_owned(),
        };
        assert_eq!(Cli::command().render_version(), format!("lattice {want}\n"));
    }
}
