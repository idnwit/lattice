use crate::args::ProbeVerb;
use crate::error::CliError;
use crate::output::Output;
use lattice_identity::x25519_public;
use lattice_link_contract::{NodeId, PathKind, PeerState};
use lattice_node::{NodeConn, NodeHandle, NodeOpError, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, PairingError, load_config};
use lattice_rpc::TEST_CHANNEL_ID;
use lattice_rpc::testkit::{EchoReq, EchoResp, StreamMeta, StreamReq};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

/// Whole probe invocation deadline used by this development harness.
///
/// Fifteen seconds comfortably covers loopback Noise/QUIC setup plus the
/// largest deterministic stream fixture (4 MiB in 4 KiB chunks) while keeping
/// a broken development invocation bounded. The value is deliberately not
/// configurable so probe behavior remains deterministic.
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const STATUS_POLL: Duration = Duration::from_millis(5);

pub(crate) fn probe(
    data_dir: Option<PathBuf>,
    relay: SocketAddr,
    peer: NodeId,
    verb: ProbeVerb,
) -> Result<Output, CliError> {
    let deadline = Deadline::start();
    validate_peer_argument(peer)?;
    let data_dir = crate::resolve_data_dir(data_dir)?;
    let config = load_config(&data_dir).map_err(config_error)?;
    require_pin(&config, peer)?;
    let bind = ephemeral_loopback(relay);
    let options = NodeOptions::through(data_dir, bind, relay);
    let node = NodeRuntime::start(&options).map_err(crate::error::node_start_error)?;
    if matches!(verb, ProbeVerb::Status) {
        // Pinning at startup has already initiated connectivity. Status is a
        // diagnostic probe: it must report that bootstrap state even when the
        // reliable connect would still be pending at the invocation deadline.
        let line = status_line(&node, peer, &deadline)?;
        return finish(node, line);
    }
    let conn = node
        .connect_with_timeout(peer, deadline.remaining())
        .map_err(connect_error)?;
    let line = run_verb(&conn, verb, &deadline)?;
    drop(conn);
    finish(node, line)
}

fn validate_peer_argument(peer: NodeId) -> Result<(), CliError> {
    if x25519_public(&peer).is_err() {
        return Err(CliError::usage("peer is not a valid connectivity identity"));
    }
    Ok(())
}

fn require_pin(config: &Config, peer: NodeId) -> Result<(), CliError> {
    if config.peers().iter().any(|pin| pin.peer_id() == peer) {
        Ok(())
    } else {
        Err(CliError::config("peer is not pinned"))
    }
}

fn ephemeral_loopback(relay: SocketAddr) -> SocketAddr {
    let ip = match relay.ip() {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
    };
    SocketAddr::new(ip, 0)
}

fn run_verb(conn: &NodeConn, verb: ProbeVerb, deadline: &Deadline) -> Result<String, CliError> {
    match verb {
        ProbeVerb::Echo(text) => echo_line(conn, &text, deadline),
        ProbeVerb::Stream { count, chunk_len } => stream_line(conn, count, chunk_len, deadline),
        ProbeVerb::Channel { count } => channel_line(conn, count, deadline),
        ProbeVerb::Status => unreachable!("status is diagnostic and runs before reliable connect"),
    }
}

fn finish(mut node: NodeHandle, line: String) -> Result<Output, CliError> {
    node.shutdown()
        .map_err(|error| CliError::io(error.to_string()))?;
    Ok(Output::with_stdout(line))
}

fn status_line(node: &NodeHandle, peer: NodeId, deadline: &Deadline) -> Result<String, CliError> {
    loop {
        let status = node.peer_status(peer);
        if status.and_then(|status| status.state) != Some(PeerState::Connecting)
            || deadline.expired()
        {
            return Ok(format_status(status));
        }
        thread::sleep(STATUS_POLL);
    }
}

fn format_status(status: Option<lattice_node::PeerStatus>) -> String {
    let state = status
        .and_then(|status| status.state)
        .map_or("none", state_name);
    let path = status
        .and_then(|status| status.path)
        .map_or("none", path_name);
    format!("ok status {state} {path}\n")
}

fn state_name(state: PeerState) -> &'static str {
    match state {
        PeerState::Connecting => "connecting",
        PeerState::Up => "up",
        PeerState::Stalled => "stalled",
        PeerState::Lost => "lost",
    }
}

fn path_name(path: PathKind) -> &'static str {
    match path {
        PathKind::Direct => "direct",
        PathKind::Relayed => "relayed",
    }
}

fn echo_line(conn: &NodeConn, text: &str, deadline: &Deadline) -> Result<String, CliError> {
    let response: EchoResp = conn
        .unary_call_with_timeout(
            "test.echo",
            &EchoReq::new(text.as_bytes().to_vec()),
            deadline.remaining(),
        )
        .map_err(operation_error)?;
    match response {
        EchoResp::Ok { data } if data == text.as_bytes() => Ok(format!("ok echo {}\n", data.len())),
        EchoResp::Ok { .. } => Err(CliError::verify("echo response bytes differ")),
        EchoResp::Err { message } => Err(CliError::protocol(format!(
            "test.echo fixture error: {message}"
        ))),
    }
}

fn stream_line(
    conn: &NodeConn,
    count: u32,
    chunk_len: u32,
    deadline: &Deadline,
) -> Result<String, CliError> {
    let expected = u64::from(count) * u64::from(chunk_len);
    let mut response = conn
        .streamed_call_with_timeout::<_, StreamMeta>(
            "test.stream",
            &StreamReq::new(count, chunk_len),
            deadline.remaining(),
        )
        .map_err(operation_error)?;
    match response.metadata() {
        StreamMeta::Meta { total_len } if *total_len == expected => {}
        StreamMeta::Meta { .. } => {
            return Err(CliError::verify("stream metadata total_len differs"));
        }
        StreamMeta::Err { message } => {
            return Err(CliError::protocol(format!(
                "test.stream fixture error: {message}"
            )));
        }
    }
    verify_stream_payload(&mut response, expected, chunk_len, deadline)?;
    Ok(format!("ok stream {expected}\n"))
}

fn verify_stream_payload(
    response: &mut lattice_node::NodeStreamedResponse<StreamMeta>,
    expected: u64,
    chunk_len: u32,
    deadline: &Deadline,
) -> Result<(), CliError> {
    let mut position = 0_u64;
    let mut buf = [0_u8; 4096];
    while position < expected {
        let read = response
            .read_payload_with_timeout(&mut buf, deadline.remaining())
            .map_err(operation_error)?;
        let Some(len) = read else {
            return Err(CliError::verify("stream payload finished early"));
        };
        verify_stream_chunk(&buf[..len], position, expected, chunk_len)?;
        position = position.saturating_add(len as u64);
    }
    let read = response
        .read_payload_with_timeout(&mut buf, deadline.remaining())
        .map_err(operation_error)?;
    if read.is_some() {
        return Err(CliError::verify("stream payload has trailing bytes"));
    }
    Ok(())
}

fn verify_stream_chunk(
    bytes: &[u8],
    position: u64,
    expected: u64,
    chunk_len: u32,
) -> Result<(), CliError> {
    if position.saturating_add(bytes.len() as u64) > expected {
        return Err(CliError::verify(
            "stream payload exceeds metadata total_len",
        ));
    }
    for (offset, byte) in bytes.iter().enumerate() {
        let absolute = position.saturating_add(offset as u64);
        let chunk = absolute / u64::from(chunk_len.max(1));
        if *byte != (chunk % 256) as u8 {
            return Err(CliError::verify("stream payload byte differs"));
        }
    }
    Ok(())
}

fn channel_line(conn: &NodeConn, count: u32, deadline: &Deadline) -> Result<String, CliError> {
    let mut channel = conn
        .open_channel_with_timeout(TEST_CHANNEL_ID, deadline.remaining())
        .map_err(operation_error)?;
    write_channel_messages(&mut channel, count, deadline)?;
    channel
        .finish()
        .map_err(|error| CliError::protocol(error.to_string()))?;
    verify_channel_echoes(&mut channel, count, deadline)?;
    Ok(format!("ok channel {count}\n"))
}

fn write_channel_messages(
    channel: &mut lattice_node::NodeChannel,
    count: u32,
    deadline: &Deadline,
) -> Result<(), CliError> {
    for index in 0..count {
        let message = probe_message(index);
        channel
            .write_postcard_with_timeout(&message, deadline.remaining())
            .map_err(operation_error)?;
    }
    Ok(())
}

fn verify_channel_echoes(
    channel: &mut lattice_node::NodeChannel,
    count: u32,
    deadline: &Deadline,
) -> Result<(), CliError> {
    for index in 0..count {
        verify_one_channel_echo(channel, index, deadline)?;
    }
    let extra = channel
        .read_message_with_timeout(deadline.remaining())
        .map_err(operation_error)?;
    if extra.is_some() {
        return Err(CliError::verify("channel returned an extra echo"));
    }
    Ok(())
}

fn verify_one_channel_echo(
    channel: &mut lattice_node::NodeChannel,
    index: u32,
    deadline: &Deadline,
) -> Result<(), CliError> {
    let frame = channel
        .read_message_with_timeout(deadline.remaining())
        .map_err(operation_error)?;
    let Some(frame) = frame else {
        return Err(CliError::verify("channel echo sequence finished early"));
    };
    let expected = lattice_rpc::encode_postcard(&probe_message(index))
        .map_err(|error| CliError::protocol(error.to_string()))?;
    if frame != expected {
        return Err(CliError::verify("channel echo bytes differ"));
    }
    Ok(())
}

fn probe_message(index: u32) -> String {
    format!("probe/{index}")
}

fn config_error(error: PairingError) -> CliError {
    CliError::config(error.to_string())
}

fn connect_error(error: NodeOpError) -> CliError {
    match error {
        NodeOpError::Deadline => CliError::timeout("probe connect deadline elapsed"),
        NodeOpError::Rpc(error) => CliError::connect(error.to_string()),
        // Probes never take an inbound stream.
        other @ NodeOpError::Taken => CliError::io(other.to_string()),
    }
}

fn operation_error(error: NodeOpError) -> CliError {
    match error {
        NodeOpError::Deadline => CliError::timeout("probe operation deadline elapsed"),
        NodeOpError::Rpc(error) => CliError::protocol(error.to_string()),
        // Probes never take an inbound stream.
        other @ NodeOpError::Taken => CliError::io(other.to_string()),
    }
}

struct Deadline {
    started: Instant,
}

impl Deadline {
    fn start() -> Self {
        Self {
            started: Instant::now(),
        }
    }

    fn remaining(&self) -> Duration {
        PROBE_TIMEOUT.saturating_sub(self.started.elapsed())
    }

    fn expired(&self) -> bool {
        self.started.elapsed() >= PROBE_TIMEOUT
    }
}

#[cfg(test)]
mod tests;
