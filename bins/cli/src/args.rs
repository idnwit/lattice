use crate::error::CliError;
use clap::{Parser, Subcommand};
use lattice_link_contract::{Chain, NodeId};
use lattice_pairing::Role;
use lattice_rpc::testkit::{ECHO_MAX_DATA, STREAM_MAX_CHUNK_LEN, STREAM_MAX_COUNT};
use std::net::SocketAddr;
use std::path::PathBuf;

/// Maximum channel probe messages (DCLI `MAX_CHANNEL_MESSAGES`).
pub(crate) const MAX_CHANNEL_MESSAGES: u32 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Args {
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) command: Command,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    Init {
        role: Role,
        chains: Vec<Chain>,
    },
    Pair,
    PairAdd {
        json: String,
    },
    RelayRun {
        listen: SocketAddr,
    },
    NodeRun {
        bind: SocketAddr,
        relay: SocketAddr,
    },
    NodeProbe {
        relay: SocketAddr,
        peer: NodeId,
        verb: ProbeVerb,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProbeVerb {
    Status,
    Echo(String),
    Stream { count: u32, chunk_len: u32 },
    Channel { count: u32 },
}

/// The raw grammar: `lattice [--data-dir <path>] <command>`.
#[derive(Debug, Parser)]
#[command(
    name = "lattice",
    disable_help_flag = true,
    disable_version_flag = true
)]
struct Cli {
    #[arg(long, value_name = "path")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
#[command(disable_help_subcommand = true)]
enum CliCommand {
    #[command(disable_help_flag = true)]
    Init {
        #[arg(long, value_name = "worker|deck")]
        role: String,
        #[arg(long = "chain", value_name = "chain")]
        chains: Vec<String>,
    },
    #[command(disable_help_flag = true)]
    Pair {
        #[command(subcommand)]
        command: Option<PairCommand>,
    },
    #[command(disable_help_flag = true)]
    Relay {
        #[command(subcommand)]
        command: RelayCommand,
    },
    #[command(disable_help_flag = true)]
    Node {
        #[command(subcommand)]
        command: NodeCommand,
    },
}

#[derive(Debug, Subcommand)]
#[command(disable_help_subcommand = true)]
enum PairCommand {
    #[command(disable_help_flag = true)]
    Add {
        #[arg(value_name = "json", allow_hyphen_values = true)]
        json: String,
    },
}

#[derive(Debug, Subcommand)]
#[command(disable_help_subcommand = true)]
enum RelayCommand {
    #[command(disable_help_flag = true)]
    Run {
        #[arg(long, value_name = "socket-addr")]
        listen: SocketAddr,
    },
}

#[derive(Debug, Subcommand)]
#[command(disable_help_subcommand = true)]
enum NodeCommand {
    #[command(disable_help_flag = true)]
    Run {
        #[arg(long, value_name = "socket-addr")]
        bind: SocketAddr,
        #[arg(long, value_name = "socket-addr")]
        relay: SocketAddr,
    },
    #[command(disable_help_flag = true)]
    Probe {
        #[arg(long, value_name = "socket-addr")]
        relay: SocketAddr,
        #[arg(long, value_name = "peer-id")]
        peer: String,
        #[command(subcommand)]
        verb: ProbeCommand,
    },
}

#[derive(Debug, Subcommand)]
#[command(disable_help_subcommand = true)]
enum ProbeCommand {
    #[command(disable_help_flag = true)]
    Status,
    #[command(disable_help_flag = true)]
    Echo {
        #[arg(value_name = "text", allow_hyphen_values = true)]
        text: String,
    },
    #[command(disable_help_flag = true)]
    Stream {
        #[arg(value_name = "count", allow_hyphen_values = true)]
        count: String,
        #[arg(value_name = "chunk-len", allow_hyphen_values = true)]
        chunk_len: String,
    },
    #[command(disable_help_flag = true)]
    Channel {
        #[arg(value_name = "count", allow_hyphen_values = true)]
        count: String,
    },
}

pub(crate) fn parse(args: &[String]) -> Result<Args, CliError> {
    let mut argv = Vec::with_capacity(args.len().saturating_add(1));
    argv.push("lattice".to_owned());
    argv.extend(args.iter().cloned());
    let cli = Cli::try_parse_from(argv).map_err(|error| usage(first_line(&error)))?;
    if cli
        .data_dir
        .as_ref()
        .is_some_and(|path| path.as_os_str().is_empty())
    {
        return Err(usage("--data-dir path must be nonempty"));
    }
    let Some(command) = cli.command else {
        return Err(usage("missing subcommand"));
    };
    let command = match command {
        CliCommand::Init { role, chains } => Command::Init {
            role: parse_role(&role)?,
            chains: chains
                .iter()
                .map(|chain| Chain::parse(chain).map_err(|_| usage("invalid --chain")))
                .collect::<Result<Vec<_>, _>>()?,
        },
        CliCommand::Pair { command } => match command {
            None => Command::Pair,
            Some(PairCommand::Add { json }) => Command::PairAdd { json },
        },
        CliCommand::Relay {
            command: RelayCommand::Run { listen },
        } => {
            if listen.port() == 0 {
                return Err(usage("socket port must be nonzero"));
            }
            Command::RelayRun { listen }
        }
        CliCommand::Node { command } => parse_node(command)?,
    };
    Ok(Args {
        data_dir: cli.data_dir,
        command,
    })
}

fn parse_node(command: NodeCommand) -> Result<Command, CliError> {
    match command {
        NodeCommand::Run { bind, relay } => {
            if bind.port() == 0 {
                return Err(usage("--bind port must be nonzero"));
            }
            Ok(Command::NodeRun { bind, relay })
        }
        NodeCommand::Probe { relay, peer, verb } => {
            let peer = NodeId::from_hex(&peer).map_err(|_| usage("invalid peer id"))?;
            Ok(Command::NodeProbe {
                relay,
                peer,
                verb: parse_probe_verb(verb)?,
            })
        }
    }
}

fn parse_probe_verb(verb: ProbeCommand) -> Result<ProbeVerb, CliError> {
    match verb {
        ProbeCommand::Status => Ok(ProbeVerb::Status),
        ProbeCommand::Echo { text } => {
            if text.len() > ECHO_MAX_DATA {
                return Err(usage("echo text exceeds 4096 bytes"));
            }
            Ok(ProbeVerb::Echo(text))
        }
        ProbeCommand::Stream { count, chunk_len } => {
            let count = parse_decimal(&count)?;
            let chunk_len = parse_decimal(&chunk_len)?;
            if count > STREAM_MAX_COUNT || chunk_len > STREAM_MAX_CHUNK_LEN {
                return Err(usage("stream arguments exceed fixture bounds"));
            }
            Ok(ProbeVerb::Stream { count, chunk_len })
        }
        ProbeCommand::Channel { count } => {
            let count = parse_decimal(&count)?;
            if !(1..=MAX_CHANNEL_MESSAGES).contains(&count) {
                return Err(usage("channel count must be in 1..=64"));
            }
            Ok(ProbeVerb::Channel { count })
        }
    }
}

fn parse_decimal(text: &str) -> Result<u32, CliError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(usage("expected a decimal u32"));
    }
    text.parse::<u32>()
        .map_err(|_| usage("decimal u32 is out of range"))
}

fn parse_role(text: &str) -> Result<Role, CliError> {
    match text {
        "worker" => Ok(Role::Worker),
        "deck" => Ok(Role::Deck),
        _ => Err(usage("--role must be worker or deck")),
    }
}

/// Clap's first rendered line without its `error: ` prefix, so the exit
/// line stays one line (DCLI-19).
fn first_line(error: &clap::Error) -> String {
    let rendered = error.to_string();
    let line = rendered.lines().next().unwrap_or_default();
    line.strip_prefix("error: ").unwrap_or(line).to_owned()
}

fn usage(message: impl Into<String>) -> CliError {
    CliError::usage(message)
}

#[cfg(test)]
mod tests;
