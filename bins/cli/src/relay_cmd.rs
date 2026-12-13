use crate::error::CliError;
use crate::output::Output;
use lattice_link_crypto::relay_proof_decision;
use lattice_relay_proto::{RelayServerConfig, RelayServerEngine};
use lattice_relay_udp::UdpRelayLoop;
use std::io::Write as _;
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
    let engine = RelayServerEngine::with_verifier(
        RelayServerConfig::default(),
        relay_proof_decision,
        os_nonce_fill,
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

fn os_nonce_fill(out: &mut [u8; lattice_relay_proto::RELAY_NONCE_BYTES]) {
    if let Err(error) = getrandom::fill(out) {
        let mut stderr = std::io::stderr().lock();
        let _ignored = writeln!(
            stderr,
            "cli.io: operating-system entropy unavailable: {error}"
        );
        std::process::exit(1);
    }
}
