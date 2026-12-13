//! Lifecycle: logs, runtime, bind, the shared relay loop, and stop signals (RB-11 to RB-20).

use crate::args::ServeArgs;
use crate::bounds;
use crate::error::RelayError;
use lattice_link_contract::NodeId;
use lattice_link_crypto::relay_proof_decision;
use lattice_log::{LogGuard, Stderr};
use lattice_relay_proto::{RELAY_NONCE_BYTES, RelayServerEngine};
use lattice_relay_udp::UdpRelayLoop;
use std::io::Write as _;

/// Log file component name: the binary's name (LG-1).
const LOG_COMPONENT: &str = "lattice-relay";

/// Serves until `SIGINT` or `SIGTERM` (`Ok`) or a fatal failure (`Err`). The log guard drops
/// before this returns, so every accepted line is flushed before the exit line (RB-15).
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
    drop(guard);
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
    let engine = RelayServerEngine::<NodeId, _, _>::with_verifier(
        bounds::config(),
        relay_proof_decision,
        os_nonce_fill,
    );
    let mut relay = UdpRelayLoop::bind(args.listen, engine)
        .await
        .map_err(|error| RelayError::bind(format!("{}: {error}", args.listen)))?;
    tracing::info!(
        listen = %relay.local_addr(),
        max_registrations = bounds::RELAY_MAX_REGISTRATIONS,
        max_pending_challenges = bounds::RELAY_MAX_PENDING_CHALLENGES,
        max_payload_bytes = bounds::RELAY_MAX_PAYLOAD_BYTES,
        max_discovery_targets = bounds::RELAY_MAX_DISCOVERY_TARGETS,
        registration_ttl_secs = bounds::RELAY_REGISTRATION_TTL.as_secs(),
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

/// Challenge nonces from operating-system entropy (CX-12). The engine's fill is infallible, so
/// an entropy failure ends the process at once with a `relay.io` exit line (RB-14).
fn os_nonce_fill(out: &mut [u8; RELAY_NONCE_BYTES]) {
    if let Err(error) = getrandom::fill(out) {
        tracing::error!(code = "relay.io", "operating-system entropy unavailable");
        let mut stderr = std::io::stderr().lock();
        // Err: stderr is gone; the nonzero exit status still reports the failure.
        let _ignored = writeln!(
            stderr,
            "relay.io: operating-system entropy unavailable: {error}"
        );
        std::process::exit(1);
    }
}
