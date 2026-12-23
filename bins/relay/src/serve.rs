//! Lifecycle: logs, runtime, bind, the shared relay loop, and stop signals (RB-11 to RB-20).

use crate::args::ServeArgs;
use crate::bounds;
use crate::error::RelayError;
use lattice_link_contract::NodeId;
use lattice_link_crypto::{relay_nonce_mac, relay_proof_decision};
use lattice_log::{LogGuard, Stderr};
use lattice_relay_proto::RelayServerEngine;
use lattice_relay_udp::UdpRelayLoop;

/// Log file component name: the binary's name (LG-1).
const LOG_COMPONENT: &str = "lattice-relay";

/// Serves until `SIGINT` or `SIGTERM` (`Ok`) or a fatal failure (`Err`). The log stops before
/// this returns, so accepted lines are flushed before the exit line (RB-15); a stuck output is
/// waited for at most `lattice-log`'s stop bound.
pub(crate) fn run(args: &ServeArgs) -> Result<(), RelayError> {
    let guard = init_log(args)?;
    let result = serve(args);
    match &result {
        Ok(()) => tracing::info!("relay stopped"),
        Err(error) => tracing::error!(
            code = error.code(),
            detail = error.message(),
            "relay failed"
        ),
    }
    guard.stop();
    result
}

/// A log directory or file unusable at start is `relay.io` (RB-19, LG-3); without one the
/// JSON lines go to stdout (RB-4).
fn init_log(args: &ServeArgs) -> Result<LogGuard, RelayError> {
    let guard = match &args.log_dir {
        Some(dir) => lattice_log::init(dir, LOG_COMPONENT, Stderr::Off),
        None => lattice_log::init_stdout(),
    };
    guard.map_err(|error| RelayError::io(format!("{}: {error}", error.code())))
}

fn serve(args: &ServeArgs) -> Result<(), RelayError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| RelayError::io(format!("runtime: {error}")))?;
    runtime.block_on(serve_async(args))
}

async fn serve_async(args: &ServeArgs) -> Result<(), RelayError> {
    let stop = StopSignals::install()?;
    let engine = RelayServerEngine::<NodeId, _, _>::new(
        bounds::config(),
        relay_proof_decision,
        relay_nonce_mac(boot_secret()?),
    );
    let mut relay = UdpRelayLoop::bind(args.listen, engine)
        .await
        .map_err(|error| RelayError::bind(format!("{}: {error}", args.listen)))?;
    if let Some(address) = args.status {
        crate::status::start(address, relay.snapshot_requests())?;
        tracing::info!(status = %address, "status page started");
    }
    tracing::info!(
        listen = %relay.local_addr(),
        max_registrations = bounds::RELAY_MAX_REGISTRATIONS,
        max_registrations_per_ip = bounds::RELAY_MAX_REGISTRATIONS_PER_IP,
        max_clients = bounds::RELAY_MAX_CLIENTS,
        max_payload_bytes = bounds::RELAY_MAX_PAYLOAD_BYTES,
        registration_ttl_secs = bounds::RELAY_REGISTRATION_TTL.as_secs(),
        flow_ttl_secs = bounds::RELAY_FLOW_TTL.as_secs(),
        challenge_ttl_secs = bounds::RELAY_CHALLENGE_TTL.as_secs(),
        "relay started"
    );
    relay
        .run(stop.recv())
        .await
        .map_err(|error| RelayError::io(format!("socket: {error}")))
}

/// `SIGINT` and `SIGTERM`, installed before the socket is bound (RB-15).
struct StopSignals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
}

impl StopSignals {
    #[cfg(unix)]
    fn install() -> Result<Self, RelayError> {
        use tokio::signal::unix::{SignalKind, signal};
        let install =
            |kind| signal(kind).map_err(|error| RelayError::io(format!("signal: {error}")));
        Ok(Self {
            interrupt: install(SignalKind::interrupt())?,
            terminate: install(SignalKind::terminate())?,
        })
    }

    #[cfg(not(unix))]
    fn install() -> Result<Self, RelayError> {
        Ok(Self {})
    }

    /// Completes at the first stop signal.
    #[cfg(unix)]
    async fn recv(mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => tracing::info!(signal = "SIGINT", "relay stopping"),
            _ = self.terminate.recv() => tracing::info!(signal = "SIGTERM", "relay stopping"),
        }
    }

    /// Completes at the first Ctrl-C.
    #[cfg(not(unix))]
    async fn recv(self) {
        // Err: no Ctrl-C handler could be installed; stopping is the safe outcome.
        tokio::signal::ctrl_c().await.ok();
        tracing::info!(signal = "ctrl-c", "relay stopping");
    }
}

/// The nonce MAC secret from operating-system entropy, fresh each boot (CX-50).
fn boot_secret() -> Result<[u8; 32], RelayError> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| RelayError::io(format!("operating-system entropy: {error}")))?;
    Ok(secret)
}
