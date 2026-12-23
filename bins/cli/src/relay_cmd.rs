use crate::error::CliError;
use crate::output::Output;
use lattice_link_crypto::{relay_nonce_mac, relay_proof_decision};
use lattice_relay_proto::{RelayServerConfig, RelayServerEngine};
use lattice_relay_udp::UdpRelayLoop;
use std::net::SocketAddr;

/// Serves the relay on the shared `UdpRelayLoop` until the process exits (DCLI-22).
pub(crate) fn run(listen: SocketAddr) -> Result<Output, CliError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| CliError::io(error.to_string()))?;
    runtime.block_on(serve(listen))
}

async fn serve(listen: SocketAddr) -> Result<Output, CliError> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| CliError::io(format!("operating-system entropy: {error}")))?;
    let engine = RelayServerEngine::new(
        RelayServerConfig::default(),
        relay_proof_decision,
        relay_nonce_mac(secret),
    );
    let mut relay = UdpRelayLoop::bind(listen, engine)
        .await
        .map_err(|error| CliError::io(error.to_string()))?;
    relay
        .run(std::future::pending())
        .await
        .map_err(|error| CliError::io(error.to_string()))?;
    Ok(Output::none())
}
