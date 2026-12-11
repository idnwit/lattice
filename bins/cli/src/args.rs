use crate::error::CliError;
use lattice_link_contract::{Chain, NodeId};
use lattice_pairing::Role;
use lattice_rpc::testkit::{STREAM_MAX_CHUNK_LEN, STREAM_MAX_COUNT};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr as _;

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

pub(crate) fn parse(args: &[String]) -> Result<Args, CliError> {
    if args.is_empty() {
        return Err(usage("missing subcommand"));
    }
    let (data_dir, offset) = parse_global(args)?;
    let Some(subcommand) = args.get(offset) else {
        return Err(usage("missing subcommand"));
    };
    let rest = &args[offset.saturating_add(1)..];
    let command = match subcommand.as_str() {
        "init" => parse_init(rest)?,
        "pair" => parse_pair(rest)?,
        "relay" => parse_relay(rest)?,
        "node" => parse_node(rest)?,
        _ => return Err(usage("unknown subcommand")),
    };
    Ok(Args { data_dir, command })
}

fn parse_global(args: &[String]) -> Result<(Option<PathBuf>, usize), CliError> {
    if args.first().is_some_and(|arg| arg != "--data-dir") {
        return Ok((None, 0));
    }
    let Some(path) = args.get(1) else {
        return Err(usage("--data-dir requires a path"));
    };
    if path.is_empty() {
        return Err(usage("--data-dir path must be nonempty"));
    }
    Ok((Some(PathBuf::from(path)), 2))
}

fn parse_init(args: &[String]) -> Result<Command, CliError> {
    let mut role = None;
    let mut chains = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--role" => {
                if role.is_some() {
                    return Err(usage("duplicate --role"));
                }
                let value = flag_value(args, &mut index, "--role")?;
                role = Some(parse_role(value)?);
            }
            "--chain" => {
                let value = flag_value(args, &mut index, "--chain")?;
                chains.push(Chain::parse(value).map_err(|_| usage("invalid --chain"))?);
            }
            _ => return Err(usage("unknown or extra init argument")),
        }
        index = index.saturating_add(1);
    }
    let role = role.ok_or_else(|| usage("missing --role"))?;
    Ok(Command::Init { role, chains })
}

fn parse_pair(args: &[String]) -> Result<Command, CliError> {
    match args {
        [] => Ok(Command::Pair),
        [add, json] if add == "add" => Ok(Command::PairAdd { json: json.clone() }),
        _ => Err(usage("pair expects no arguments or `add <json>`")),
    }
}

fn parse_relay(args: &[String]) -> Result<Command, CliError> {
    let [run, rest @ ..] = args else {
        return Err(usage("relay expects `run --listen <socket-addr>`"));
    };
    if run != "run" {
        return Err(usage("unknown relay subcommand"));
    }
    let listen = required_socket(rest, "--listen", true)?;
    Ok(Command::RelayRun { listen })
}

fn parse_node(args: &[String]) -> Result<Command, CliError> {
    let Some((mode, rest)) = args.split_first() else {
        return Err(usage("node expects run or probe"));
    };
    match mode.as_str() {
        "run" => parse_node_run(rest),
        "probe" => parse_probe(rest),
        _ => Err(usage("unknown node subcommand")),
    }
}

fn parse_node_run(args: &[String]) -> Result<Command, CliError> {
    let flags = parse_two_socket_flags(args, "--bind", "--relay")?;
    let bind = flags.0;
    if bind.port() == 0 {
        return Err(usage("--bind port must be nonzero"));
    }
    Ok(Command::NodeRun {
        bind,
        relay: flags.1,
    })
}

fn parse_probe(args: &[String]) -> Result<Command, CliError> {
    let mut relay = None;
    let mut peer = None;
    let mut index = 0;
    while index < args.len() && args[index].starts_with("--") {
        let value = flag_value(args, &mut index, "probe flag")?;
        match args[index.saturating_sub(1)].as_str() {
            "--relay" => set_once(&mut relay, parse_socket(value, false)?, "--relay")?,
            "--peer" => set_once(&mut peer, parse_peer(value)?, "--peer")?,
            _ => return Err(usage("unknown probe flag")),
        }
        index = index.saturating_add(1);
    }
    let relay = relay.ok_or_else(|| usage("missing --relay"))?;
    let peer = peer.ok_or_else(|| usage("missing --peer"))?;
    let verb = parse_probe_verb(&args[index..])?;
    Ok(Command::NodeProbe { relay, peer, verb })
}

fn parse_probe_verb(args: &[String]) -> Result<ProbeVerb, CliError> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(usage("missing probe verb"));
    };
    match (verb.as_str(), rest) {
        ("status", []) => Ok(ProbeVerb::Status),
        ("echo", [text]) if text.len() <= lattice_rpc::testkit::ECHO_MAX_DATA => {
            Ok(ProbeVerb::Echo(text.clone()))
        }
        ("echo", [_]) => Err(usage("echo text exceeds 4096 bytes")),
        ("stream", [count, chunk_len]) => parse_stream(count, chunk_len),
        ("channel", [count]) => parse_channel(count),
        _ => Err(usage("invalid probe verb arguments")),
    }
}

fn parse_stream(count: &str, chunk_len: &str) -> Result<ProbeVerb, CliError> {
    let count = parse_decimal(count)?;
    let chunk_len = parse_decimal(chunk_len)?;
    if count > STREAM_MAX_COUNT || chunk_len > STREAM_MAX_CHUNK_LEN {
        return Err(usage("stream arguments exceed fixture bounds"));
    }
    Ok(ProbeVerb::Stream { count, chunk_len })
}

fn parse_channel(count: &str) -> Result<ProbeVerb, CliError> {
    let count = parse_decimal(count)?;
    if !(1..=MAX_CHANNEL_MESSAGES).contains(&count) {
        return Err(usage("channel count must be in 1..=64"));
    }
    Ok(ProbeVerb::Channel { count })
}

fn parse_decimal(text: &str) -> Result<u32, CliError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(usage("expected a decimal u32"));
    }
    text.parse::<u32>()
        .map_err(|_| usage("decimal u32 is out of range"))
}

fn parse_two_socket_flags(
    args: &[String],
    first: &'static str,
    second: &'static str,
) -> Result<(SocketAddr, SocketAddr), CliError> {
    let mut first_value = None;
    let mut second_value = None;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = flag_value(args, &mut index, flag)?;
        let nonzero = flag == first;
        match flag {
            _ if flag == first => set_once(&mut first_value, parse_socket(value, nonzero)?, first)?,
            _ if flag == second => {
                set_once(&mut second_value, parse_socket(value, false)?, second)?;
            }
            _ => return Err(usage("unknown node run flag")),
        }
        index = index.saturating_add(1);
    }
    let first_value = first_value.ok_or_else(|| usage(format!("missing {first}")))?;
    let second_value = second_value.ok_or_else(|| usage(format!("missing {second}")))?;
    Ok((first_value, second_value))
}

fn required_socket(
    args: &[String],
    flag: &'static str,
    nonzero: bool,
) -> Result<SocketAddr, CliError> {
    if args.len() != 2 || args[0] != flag {
        return Err(usage(format!("expected exactly `{flag} <socket-addr>`")));
    }
    parse_socket(&args[1], nonzero)
}

fn parse_socket(text: &str, nonzero: bool) -> Result<SocketAddr, CliError> {
    let addr =
        SocketAddr::from_str(text).map_err(|_| usage("invalid IP-literal socket address"))?;
    if nonzero && addr.port() == 0 {
        return Err(usage("socket port must be nonzero"));
    }
    Ok(addr)
}

fn parse_peer(text: &str) -> Result<NodeId, CliError> {
    NodeId::from_hex(text).map_err(|_| usage("invalid peer id"))
}

fn parse_role(text: &str) -> Result<Role, CliError> {
    match text {
        "worker" => Ok(Role::Worker),
        "deck" => Ok(Role::Deck),
        _ => Err(usage("--role must be worker or deck")),
    }
}

fn flag_value<'a>(args: &'a [String], index: &mut usize, flag: &str) -> Result<&'a str, CliError> {
    let Some(value) = args.get(index.saturating_add(1)) else {
        return Err(usage(format!("{flag} requires a value")));
    };
    *index = index.saturating_add(1);
    Ok(value)
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &'static str) -> Result<(), CliError> {
    if slot.replace(value).is_some() {
        return Err(usage(format!("duplicate {flag}")));
    }
    Ok(())
}

fn usage(message: impl Into<String>) -> CliError {
    CliError::usage(message)
}

#[cfg(test)]
mod tests;
