//! `lattice` CLI. It runs on workers only (specs/01-pairing.md, CLI; D53): the deck is
//! GUI-only.
//!
//! - `lattice add-deck`: pairs this worker with a deck. Reads the invite code from stdin
//!   only, and sends one `AddDeck` to the running `latticed` over its control socket; the
//!   daemon pairs (specs/01-pairing.md, CLI rules 1–3; specs/11-control-socket.md).
//! - `lattice config list|get|set|reset|edit`: the worker config (specs/10-settings.md,
//!   CLI). Asks the running `latticed`; without one, it reads the file, or writes it while
//!   holding the `worker/` lock.

// Binaries may print (.rules/engineering.md, Lints).
#![allow(clippy::print_stdout)]

mod add_deck;
mod config;

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};

/// Overrides the data dir (specs/01-pairing.md, Files).
const DATA_DIR_ENV: &str = "LATTICE_DATA_DIR";

/// Command-line arguments.
#[derive(Debug, Parser)]
#[command(version, about)]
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::AddDeck { name } => add_deck::run(name, &data_dir()?).await,
        Cmd::Config { cmd } => config::run(cmd, &data_dir()?).await,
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
